use crate::{mock::*, AppStatus, Error, KybStatus, KycAttestations, KycGateways, NextAttestationId};
use frame_support::{assert_noop, assert_ok, traits::Currency, BoundedVec};
use sp_core::Pair;
use sp_runtime::MultiSignature;

fn company(name: &str) -> BoundedVec<u8, MaxCompanyLen> {
	name.as_bytes().to_vec().try_into().unwrap()
}

fn last_revoked_attester() -> sp_runtime::AccountId32 {
	System::events()
		.into_iter()
		.rev()
		.find_map(|record| match record.event {
			RuntimeEvent::Identity(crate::Event::KycRevoked { attester, .. }) => Some(attester),
			_ => None,
		})
		.expect("KycRevoked")
}

#[test]
fn gateway_writes_kyc_without_country_or_person_code() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(kyc_a());
		assert_eq!(list.len(), 1);
		assert_eq!(list[0].attestation_id, 0);
		assert_eq!(list[0].level, 3);
		assert!(list[0].certified_zooz);
		assert_eq!(list[0].expires_at, EXPIRY);
		assert_eq!(list[0].app_id, None);
	});
}

#[test]
fn chain_does_not_refuse_a_second_kyc_of_another_address() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 1, true, EXPIRY));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_b(), 3, true, EXPIRY));
		assert_eq!(KycAttestations::<Test>::get(kyc_b())[0].level, 3);
	});
}

#[test]
fn same_gateway_renews_its_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 1, true, EXPIRY));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(kyc_a());
		assert_eq!(list.len(), 1);
		assert_eq!(list[0].attestation_id, 1);
		assert_eq!(list[0].level, 3);
	});
}

#[test]
fn two_apps_may_each_hold_one_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("A")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		let owner_b = account(&pair("OwnerB"));
		let attester_b = pair("AttesterB");
		let _ = Balances::make_free_balance_be(&owner_b, 1_000 * UNIT);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner_b.clone()), company("B")));
		bind_attester(owner_b, 1, &attester_b);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			1,
			true,
			EXPIRY
		));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(account(&attester_b)),
			kyc_a(),
			2,
			true,
			EXPIRY
		));
		assert_eq!(KycAttestations::<Test>::get(kyc_a()).len(), 2);
	});
}

#[test]
fn stranger_cannot_attest() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(stranger()), kyc_a(), 3, true, EXPIRY),
			Error::<Test>::NotAttester
		);
	});
}

#[test]
fn unapproved_app_writes_uncertified_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			2,
			false,
			EXPIRY
		));
		assert!(!KycAttestations::<Test>::get(kyc_a())[0].certified_zooz);
	});
}

#[test]
fn approved_app_writes_certified_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_kyb(RuntimeOrigin::root(), 0, KybStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert!(KycAttestations::<Test>::get(kyc_a())[0].certified_zooz);
	});
}

#[test]
fn bad_level_and_expiry_are_refused() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 4, true, EXPIRY),
			Error::<Test>::BadLevel
		);
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, START),
			Error::<Test>::BadExpiry
		);
		assert_noop!(
			Identity::attest_kyc(
				RuntimeOrigin::signed(gateway()),
				kyc_a(),
				3,
				true,
				START + TEN_YEARS_MS + 1
			),
			Error::<Test>::BadExpiry
		);
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, u64::MAX),
			Error::<Test>::BadExpiry
		);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(gateway()),
			kyc_a(),
			3,
			true,
			START + TEN_YEARS_MS
		));
	});
}

#[test]
fn attester_revokes_one_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert_ok!(Identity::revoke_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 0));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
	});
}

#[test]
fn holder_erases_every_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 1, true, EXPIRY));
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert_noop!(Identity::erase_kyc(RuntimeOrigin::signed(stranger())), Error::<Test>::UnknownKyc);
		assert_ok!(Identity::erase_kyc(RuntimeOrigin::signed(kyc_a())));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
		assert_eq!(NextAttestationId::<Test>::get(kyc_a()), 2);
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 2, true, EXPIRY));
		assert_eq!(KycAttestations::<Test>::get(kyc_a())[0].attestation_id, 2);
	});
}

#[test]
fn expired_attestation_can_be_dropped_and_is_inactive() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert_eq!(Identity::active_attestations(&kyc_a()).len(), 1);
		assert_noop!(
			Identity::expire_kyc(RuntimeOrigin::signed(stranger()), kyc_a(), 0),
			Error::<Test>::NotExpired
		);
		set_now(EXPIRY);
		assert!(Identity::active_attestations(&kyc_a()).is_empty());
		assert_ok!(Identity::expire_kyc(RuntimeOrigin::signed(stranger()), kyc_a(), 0));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
	});
}

#[test]
fn suspended_app_cannot_attest() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(app_attester()), kyc_a(), 2, true, EXPIRY),
			Error::<Test>::AppSuspended
		);
	});
}

#[test]
fn admin_can_force_revoke() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert_ok!(Identity::force_revoke_kyc(RuntimeOrigin::root(), kyc_a(), 0));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
		assert_eq!(last_revoked_attester(), gateway());
	});
}

#[test]
fn open_app_cannot_fill_all_kyc_slots_and_block_certified() {
	new_test_ext().execute_with(|| {
		for i in 0..8 {
			let owner = account(&pair(&format!("SpamOwner{i}")));
			let attester = pair(&format!("SpamAttester{i}"));
			let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
			assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Spam")));
			bind_attester(owner, i, &attester);
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(account(&attester)),
				kyc_a(),
				1,
				true,
				EXPIRY
			));
		}
		assert_eq!(KycAttestations::<Test>::get(kyc_a()).len(), 8);
		let owner = account(&pair("SpamOwner8"));
		let attester = pair("SpamAttester8");
		let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Spam")));
		bind_attester(owner, 8, &attester);
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(account(&attester)), kyc_a(), 1, true, EXPIRY),
			Error::<Test>::TooManyUncertifiedAttestations
		);
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(kyc_a());
		assert_eq!(list.len(), 9);
		assert!(list[8].certified_zooz);
	});
}

#[test]
fn register_app_holds_100_until_close_even_after_certification() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&app_owner());
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), 0));
		assert_eq!(Balances::free_balance(&app_owner()), before);

		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Cert")));
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 1, AppStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 1, true));
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert!(crate::Apps::<Test>::get(1).unwrap().deposit_held);
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), 1));
		assert_eq!(Balances::free_balance(&app_owner()), before);
	});
}

#[test]
fn suspended_app_keeps_the_registration_deposit() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&app_owner());
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Abuse")));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert_noop!(
			Identity::close_app(RuntimeOrigin::signed(app_owner()), 0),
			Error::<Test>::AppSuspended
		);
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert!(crate::Apps::<Test>::get(0).is_some());
	});
}

#[test]
fn suspended_certified_app_keeps_the_registration_deposit() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&app_owner());
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Cert")));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_noop!(
			Identity::close_app(RuntimeOrigin::signed(app_owner()), 0),
			Error::<Test>::AppSuspended
		);
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);
		assert!(crate::Apps::<Test>::get(0).is_some());
	});
}

#[test]
fn closed_app_cannot_attest_or_revoke() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			2,
			true,
			EXPIRY
		));
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), 0));
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(app_attester()), kyc_a(), 3, true, EXPIRY),
			Error::<Test>::NotAttester
		);
		assert_noop!(
			Identity::revoke_kyc(RuntimeOrigin::signed(app_attester()), kyc_a(), 0),
			Error::<Test>::NotAttester
		);
		assert_noop!(
			Identity::close_app(RuntimeOrigin::signed(app_owner()), 0),
			Error::<Test>::UnknownApp
		);
	});
}

#[test]
fn foundation_can_change_the_deposit_for_new_apps_only() {
	new_test_ext().execute_with(|| {
		assert_eq!(crate::AppDepositAmount::<Test>::get(), 100 * UNIT);
		assert_noop!(
			Identity::set_app_deposit(RuntimeOrigin::signed(app_owner()), 250 * UNIT),
			sp_runtime::DispatchError::BadOrigin
		);
		let before = Balances::free_balance(&app_owner());
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Old")));
		assert_ok!(Identity::set_app_deposit(RuntimeOrigin::root(), 250 * UNIT));
		assert_eq!(crate::AppDepositAmount::<Test>::get(), 250 * UNIT);
		assert_eq!(crate::Apps::<Test>::get(0).unwrap().deposit, 100 * UNIT);
		assert_eq!(Balances::free_balance(&app_owner()), before - 100 * UNIT);

		let owner_b = account(&pair("OwnerB"));
		let _ = Balances::make_free_balance_be(&owner_b, 1_000 * UNIT);
		let before_b = Balances::free_balance(&owner_b);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner_b.clone()), company("New")));
		assert_eq!(crate::Apps::<Test>::get(1).unwrap().deposit, 250 * UNIT);
		assert_eq!(Balances::free_balance(&owner_b), before_b - 250 * UNIT);

		assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), 0));
		assert_eq!(Balances::free_balance(&app_owner()), before);
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(owner_b), 1));
		assert_eq!(Balances::free_balance(&account(&pair("OwnerB"))), before_b);
	});
}

#[test]
fn certified_app_loses_approval_when_the_attester_changes() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert!(Identity::active_attestations(&kyc_a())[0].certified_zooz);

		bind_attester(app_owner(), 0, &app_attester_pair());
		assert!(crate::Apps::<Test>::get(0).unwrap().identity_attester_approved);

		let next = pair("NextAttester");
		bind_attester(app_owner(), 0, &next);
		let app = crate::Apps::<Test>::get(0).unwrap();
		assert!(!app.identity_attester_approved);
		assert_eq!(app.attester, Some(account(&next)));
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(account(&next)),
			kyc_b(),
			2,
			true,
			EXPIRY
		));
		assert!(!KycAttestations::<Test>::get(kyc_b())[0].certified_zooz);

		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(account(&next)),
			kyc_b(),
			3,
			true,
			EXPIRY
		));
		assert!(KycAttestations::<Test>::get(kyc_b())[0].certified_zooz);
	});
}

#[test]
fn register_app_without_deposit_is_refused() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::register_app(RuntimeOrigin::signed(account(&pair("Poor"))), company("Poor")),
			Error::<Test>::InsufficientDeposit
		);
	});
}

#[test]
fn set_app_attester_needs_the_attester_signature() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		assert_noop!(
			Identity::set_app_attester(
				RuntimeOrigin::signed(app_owner()),
				0,
				app_attester(),
				consent_expiry(),
				MultiSignature::Sr25519(stranger_pair().sign(b"nope")),
			),
			Error::<Test>::BadAttesterSignature
		);
		bind_attester(app_owner(), 0, &app_attester_pair());
	});
}

#[test]
fn foundation_attester_cannot_be_bound_to_an_app() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		assert_noop!(
			Identity::set_app_attester(
				RuntimeOrigin::signed(app_owner()),
				0,
				gateway(),
				consent_expiry(),
				consent(0, &app_owner(), &gateway_pair()),
			),
			Error::<Test>::FoundationAttester
		);
	});
}

#[test]
fn admin_can_release_a_taken_attester() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Squat")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		let owner_b = account(&pair("OwnerB"));
		let _ = Balances::make_free_balance_be(&owner_b, 1_000 * UNIT);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner_b.clone()), company("Legit")));
		assert_noop!(
			Identity::set_app_attester(
				RuntimeOrigin::signed(owner_b.clone()),
				1,
				app_attester(),
				consent_expiry(),
				consent(1, &owner_b, &app_attester_pair()),
			),
			Error::<Test>::AttesterTaken
		);
		assert_ok!(Identity::release_app_attester(RuntimeOrigin::root(), app_attester()));
		bind_attester(owner_b, 1, &app_attester_pair());
	});
}

#[test]
fn suspended_kyc_reads_uncertified_and_frees_its_slot() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert!(Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		let active = Identity::active_attestations(&kyc_a());
		assert_eq!(active.len(), 1);
		assert!(!active[0].certified_zooz);
		assert_ok!(Identity::revoke_kyc(RuntimeOrigin::signed(app_attester()), kyc_a(), 0));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
	});
}

#[test]
fn suspended_kyc_does_not_block_a_new_certified_write() {
	new_test_ext().execute_with(|| {
		for i in 0..8 {
			let owner = account(&pair(&format!("FillOwner{i}")));
			let attester = pair(&format!("FillAttester{i}"));
			let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
			assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Fill")));
			bind_attester(owner, i, &attester);
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(account(&attester)),
				kyc_a(),
				1,
				true,
				EXPIRY
			));
		}
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		let owner = account(&pair("FillOwner8"));
		let attester = pair("FillAttester8");
		let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Fill")));
		bind_attester(owner, 8, &attester);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(account(&attester)),
			kyc_a(),
			1,
			true,
			EXPIRY
		));
	});
}

#[test]
fn foundation_purges_suspended_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			2,
			true,
			EXPIRY
		));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert_noop!(
			Identity::purge_suspended_kyc(RuntimeOrigin::root(), kyc_a()),
			Error::<Test>::NothingToPurge
		);
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_ok!(Identity::purge_suspended_kyc(RuntimeOrigin::root(), kyc_a()));
		let list = KycAttestations::<Test>::get(kyc_a());
		assert_eq!(list.len(), 1);
		assert_eq!(list[0].attester, gateway());
	});
}

fn approve_app(app_id: u32) {
	assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), app_id, AppStatus::Approved));
	assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), app_id, true));
}

#[test]
fn attack_reapproval_does_not_certify_kyc_written_while_open() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			2,
			true,
			EXPIRY
		));
		assert!(!KycAttestations::<Test>::get(kyc_a())[0].certified_zooz);
		approve_app(0);
		let live = Identity::active_attestations(&kyc_a());
		assert_eq!(live.len(), 1);
		assert!(!live[0].certified_zooz);
	});
}

#[test]
fn attack_reapproval_does_not_certify_kyc_of_a_replaced_key() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		approve_app(0);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert!(Identity::active_attestations(&kyc_a())[0].certified_zooz);
		let replacement = pair("Replacement");
		bind_attester(app_owner(), 0, &replacement);
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
		approve_app(0);
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_ok!(Identity::revoke_kyc(
			RuntimeOrigin::signed(account(&replacement)),
			kyc_a(),
			0
		));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
	});
}

#[test]
fn attack_suspended_app_reads_uncertified_even_if_snapshot_was_true() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		approve_app(0);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			3,
			true,
			EXPIRY
		));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
	});
}

#[test]
fn attack_closed_app_kyc_frees_slots_and_can_be_purged() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		bind_attester(app_owner(), 0, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			1,
			true,
			EXPIRY
		));
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), 0));
		assert_eq!(KycAttestations::<Test>::get(kyc_a()).len(), 1);
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_ok!(Identity::purge_suspended_kyc(RuntimeOrigin::root(), kyc_a()));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(kyc_a());
		assert_eq!(list.len(), 1);
		assert_eq!(list[0].attester, gateway());
	});
}

#[test]
fn attack_one_caution_cannot_fill_eight_uncertified_slots() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&app_owner());
		for i in 0..8 {
			assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Reuse")));
			bind_attester(app_owner(), i, &app_attester_pair());
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(app_attester()),
				kyc_a(),
				1,
				true,
				EXPIRY
			));
			assert_ok!(Identity::close_app(RuntimeOrigin::signed(app_owner()), i));
			assert_eq!(Balances::free_balance(&app_owner()), before);
		}
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("Last")));
		bind_attester(app_owner(), 8, &app_attester_pair());
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(app_attester()),
			kyc_a(),
			1,
			true,
			EXPIRY
		));
		assert_eq!(Identity::active_attestations(&kyc_a()).len(), 1);
		let owner = account(&pair("Honest"));
		let attester = pair("HonestAttester");
		let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Honest")));
		bind_attester(owner, 9, &attester);
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(account(&attester)),
			kyc_a(),
			1,
			true,
			EXPIRY
		));
	});
}

#[test]
fn attack_foundation_gateway_can_still_write_certified_kyc() {
	new_test_ext().execute_with(|| {
		for i in 0..8 {
			let owner = account(&pair(&format!("FillOwner{i}")));
			let attester = pair(&format!("FillAttester{i}"));
			let _ = Balances::make_free_balance_be(&owner, 1_000 * UNIT);
			assert_ok!(Identity::register_app(RuntimeOrigin::signed(owner.clone()), company("Fill")));
			bind_attester(owner, i, &attester);
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(account(&attester)),
				kyc_a(),
				1,
				true,
				EXPIRY
			));
		}
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert!(Identity::active_attestations(&kyc_a())
			.iter()
			.any(|record| record.attester == gateway() && record.certified_zooz));
	});
}

#[test]
fn attack_released_consent_cannot_be_reused() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		let expires_at = consent_expiry();
		let signature = consent_until(0, &app_owner(), &app_attester_pair(), expires_at);
		assert_ok!(Identity::set_app_attester(
			RuntimeOrigin::signed(app_owner()),
			0,
			app_attester(),
			expires_at,
			signature.clone()
		));
		assert_ok!(Identity::release_app_attester(RuntimeOrigin::root(), app_attester()));
		assert_noop!(
			Identity::set_app_attester(
				RuntimeOrigin::signed(app_owner()),
				0,
				app_attester(),
				expires_at,
				signature
			),
			Error::<Test>::BadAttesterSignature
		);
	});
}

#[test]
fn attack_expired_consent_is_refused() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(app_owner()), company("App")));
		let expires_at = START + 1_000;
		let signature = consent_until(0, &app_owner(), &app_attester_pair(), expires_at);
		set_now(START + 2_000);
		assert_noop!(
			Identity::set_app_attester(
				RuntimeOrigin::signed(app_owner()),
				0,
				app_attester(),
				expires_at,
				signature
			),
			Error::<Test>::ConsentExpired
		);
	});
}

#[test]
fn attack_rotated_gateway_key_can_revoke_old_foundation_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 3, true, EXPIRY));
		assert!(Identity::active_attestations(&kyc_a())[0].certified_zooz);
		let next = pair("Gateway2");
		let _ = Balances::make_free_balance_be(&account(&next), 1_000 * UNIT);
		rotate_gateway(account(&next));
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_noop!(
			Identity::revoke_kyc(RuntimeOrigin::signed(gateway()), kyc_a(), 0),
			Error::<Test>::NotAttester
		);
		assert_ok!(Identity::revoke_kyc(RuntimeOrigin::signed(account(&next)), kyc_a(), 0));
		assert!(KycAttestations::<Test>::get(kyc_a()).is_empty());
	});
}

#[test]
fn attack_gateway_id_zero_is_refused_and_name_is_stored() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::approve_kyc_gateway(
				RuntimeOrigin::root(),
				0,
				stranger(),
				b"ZOOZ".to_vec().try_into().unwrap(),
				1
			),
			Error::<Test>::BadGatewayId
		);
		assert_ok!(Identity::approve_kyc_gateway(
			RuntimeOrigin::root(),
			1,
			stranger(),
			b"Gov X".to_vec().try_into().unwrap(),
			2
		));
		let g = KycGateways::<Test>::get(1).unwrap();
		assert_eq!(g.name.to_vec(), b"Gov X");
		assert_eq!(g.anti_duplicate, 2);
		assert!(g.approved);
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(stranger()), kyc_a(), 2, true, EXPIRY));
		assert!(Identity::active_attestations(&kyc_a())[0].certified_zooz);
		assert_ok!(Identity::withdraw_kyc_gateway(RuntimeOrigin::root(), 1));
		assert!(!Identity::active_attestations(&kyc_a())[0].certified_zooz);
	});
}
