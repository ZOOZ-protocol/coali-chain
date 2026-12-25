use crate::{mock::*, AppStatus, Error, KybStatus, KycAttestations, NextAttestationId};
use frame_support::{assert_noop, assert_ok, BoundedVec};

fn company(name: &str) -> BoundedVec<u8, MaxCompanyLen> {
	name.as_bytes().to_vec().try_into().unwrap()
}

#[test]
fn gateway_writes_kyc_without_country_or_person_code() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(KYC_A);
		assert_eq!(list.len(), 1);
		assert_eq!(list[0].attestation_id, 0);
		assert_eq!(list[0].level, 3);
		assert!(list[0].certified_zooz);
		assert_eq!(list[0].expires_at, EXPIRY);
	});
}

#[test]
fn chain_does_not_refuse_a_second_kyc_of_another_address() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 1, true, EXPIRY));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_B, 3, true, EXPIRY));
		assert_eq!(KycAttestations::<Test>::get(KYC_B)[0].level, 3);
	});
}

#[test]
fn same_address_may_hold_several_attestations() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 1, true, EXPIRY));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(KYC_A);
		assert_eq!(list.len(), 2);
		assert_eq!(list[1].attestation_id, 1);
		assert_eq!(list[1].level, 3);
	});
}

#[test]
fn stranger_cannot_attest() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(STRANGER), KYC_A, 3, true, EXPIRY),
			Error::<Test>::NotAttester
		);
	});
}

#[test]
fn unapproved_app_writes_uncertified_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("App")));
		assert_ok!(Identity::set_app_attester(RuntimeOrigin::signed(APP_OWNER), 0, APP_ATTESTER));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(APP_ATTESTER),
			KYC_A,
			2,
			false,
			EXPIRY
		));
		assert!(!KycAttestations::<Test>::get(KYC_A)[0].certified_zooz);
	});
}

#[test]
fn approved_app_writes_certified_kyc() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("App")));
		assert_ok!(Identity::set_app_attester(RuntimeOrigin::signed(APP_OWNER), 0, APP_ATTESTER));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_kyb(RuntimeOrigin::root(), 0, KybStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(APP_ATTESTER),
			KYC_A,
			3,
			true,
			EXPIRY
		));
		assert!(KycAttestations::<Test>::get(KYC_A)[0].certified_zooz);
	});
}

#[test]
fn bad_level_and_expiry_are_refused() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 4, true, EXPIRY),
			Error::<Test>::BadLevel
		);
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, START),
			Error::<Test>::BadExpiry
		);
	});
}

#[test]
fn attester_revokes_one_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		assert_ok!(Identity::revoke_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 0));
		assert!(KycAttestations::<Test>::get(KYC_A).is_empty());
	});
}

#[test]
fn holder_erases_every_attestation() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 1, true, EXPIRY));
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		assert_noop!(Identity::erase_kyc(RuntimeOrigin::signed(STRANGER)), Error::<Test>::UnknownKyc);
		assert_ok!(Identity::erase_kyc(RuntimeOrigin::signed(KYC_A)));
		assert!(KycAttestations::<Test>::get(KYC_A).is_empty());
		assert_eq!(NextAttestationId::<Test>::get(KYC_A), 2);
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 2, true, EXPIRY));
		assert_eq!(KycAttestations::<Test>::get(KYC_A)[0].attestation_id, 2);
	});
}

#[test]
fn expired_attestation_can_be_dropped_and_is_inactive() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		assert_eq!(Identity::active_attestations(&KYC_A).len(), 1);
		assert_noop!(
			Identity::expire_kyc(RuntimeOrigin::signed(STRANGER), KYC_A, 0),
			Error::<Test>::NotExpired
		);
		set_now(EXPIRY);
		assert!(Identity::active_attestations(&KYC_A).is_empty());
		assert_ok!(Identity::expire_kyc(RuntimeOrigin::signed(STRANGER), KYC_A, 0));
		assert!(KycAttestations::<Test>::get(KYC_A).is_empty());
	});
}

#[test]
fn suspended_app_cannot_attest() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("App")));
		assert_ok!(Identity::set_app_attester(RuntimeOrigin::signed(APP_OWNER), 0, APP_ATTESTER));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(APP_ATTESTER), KYC_A, 2, true, EXPIRY),
			Error::<Test>::AppSuspended
		);
	});
}

#[test]
fn admin_can_force_revoke() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		assert_ok!(Identity::force_revoke_kyc(RuntimeOrigin::root(), KYC_A, 0));
		assert!(KycAttestations::<Test>::get(KYC_A).is_empty());
	});
}

#[test]
fn open_app_cannot_fill_all_kyc_slots_and_block_certified() {
	new_test_ext().execute_with(|| {
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("Spam")));
		assert_ok!(Identity::set_app_attester(RuntimeOrigin::signed(APP_OWNER), 0, APP_ATTESTER));
		for _ in 0..8 {
			assert_ok!(Identity::attest_kyc(
				RuntimeOrigin::signed(APP_ATTESTER),
				KYC_A,
				1,
				true,
				EXPIRY
			));
		}
		assert_eq!(KycAttestations::<Test>::get(KYC_A).len(), 8);
		assert_noop!(
			Identity::attest_kyc(RuntimeOrigin::signed(APP_ATTESTER), KYC_A, 1, true, EXPIRY),
			Error::<Test>::TooManyUncertifiedAttestations
		);
		assert_ok!(Identity::attest_kyc(RuntimeOrigin::signed(GATEWAY), KYC_A, 3, true, EXPIRY));
		let list = KycAttestations::<Test>::get(KYC_A);
		assert_eq!(list.len(), 9);
		assert!(list[8].certified_zooz);
	});
}

#[test]
fn register_app_holds_100_and_refunds_on_close_or_certification() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&APP_OWNER);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("App")));
		assert_eq!(Balances::free_balance(&APP_OWNER), before - 100 * UNIT);
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(APP_OWNER), 0));
		assert_eq!(Balances::free_balance(&APP_OWNER), before);

		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("Cert")));
		assert_eq!(Balances::free_balance(&APP_OWNER), before - 100 * UNIT);
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 1, AppStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 1, true));
		assert_eq!(Balances::free_balance(&APP_OWNER), before);
	});
}

#[test]
fn suspended_app_keeps_the_registration_deposit() {
	new_test_ext().execute_with(|| {
		let before = Balances::free_balance(&APP_OWNER);
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(APP_OWNER), company("Abuse")));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Suspended));
		assert_eq!(Balances::free_balance(&APP_OWNER), before - 100 * UNIT);
		assert_ok!(Identity::close_app(RuntimeOrigin::signed(APP_OWNER), 0));
		assert_eq!(Balances::free_balance(&APP_OWNER), before - 100 * UNIT);
	});
}

#[test]
fn register_app_without_deposit_is_refused() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Identity::register_app(
				RuntimeOrigin::signed(sp_runtime::AccountId32::new([9u8; 32])),
				company("Poor")
			),
			Error::<Test>::InsufficientDeposit
		);
	});
}
