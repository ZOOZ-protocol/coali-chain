//! Identity v2 on the real runtime: KYC on a sub-address, old yes/no path unchanged.
//! Runtime 217: no country and no person code on the KYC record.

use coali_runtime::{
	AccountId, BuildStorage, Identity, ProofOfTrust, Runtime, RuntimeGenesisConfig, RuntimeOrigin,
	System, UNIT,
};
use frame_support::{assert_noop, assert_ok};
use pallet_identity::{AppStatus, KybStatus};
use sp_core::Pair;
use sp_keyring::Sr25519Keyring;
use sp_runtime::MultiSignature;

const START_MS: u64 = 1_800_000_000_000;
const EXPIRY_MS: u64 = START_MS + 86_400_000;

fn alice() -> AccountId {
	Sr25519Keyring::Alice.to_account_id()
}
fn bob() -> AccountId {
	Sr25519Keyring::Bob.to_account_id()
}
fn charlie() -> AccountId {
	Sr25519Keyring::Charlie.to_account_id()
}

fn new_ext() -> sp_io::TestExternalities {
	let mut genesis = RuntimeGenesisConfig::default();
	genesis.balances.balances =
		vec![(alice(), 1_000 * UNIT), (bob(), 1_000 * UNIT), (charlie(), 1_000 * UNIT)];
	genesis.proof_of_trust.identity_attesters = vec![alice()];
	genesis.sudo.key = Some(alice());
	let mut ext: sp_io::TestExternalities = genesis.build_storage().unwrap().into();
	ext.execute_with(|| {
		System::set_block_number(1);
		pallet_timestamp::Now::<Runtime>::put(START_MS);
	});
	ext
}

#[test]
fn gateway_kyc_stays_on_the_sub_address() {
	new_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(alice()),
			bob(),
			3,
			true,
			EXPIRY_MS
		));
		assert_eq!(pallet_identity::KycAttestations::<Runtime>::get(bob()).len(), 1);
		assert!(pallet_proof_of_trust::Verified::<Runtime>::get(bob()).is_none());
		assert!(pallet_proof_of_trust::Verified::<Runtime>::get(charlie()).is_none());
	});
}

#[test]
fn old_yes_no_stamp_still_writes_verified() {
	new_ext().execute_with(|| {
		assert_ok!(ProofOfTrust::attest_identity(RuntimeOrigin::signed(alice()), charlie(), true));
		assert_eq!(pallet_proof_of_trust::Verified::<Runtime>::get(charlie()), Some(alice()));
	});
}

#[test]
fn chain_does_not_refuse_a_second_address() {
	new_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(alice()),
			bob(),
			1,
			true,
			EXPIRY_MS
		));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(alice()),
			charlie(),
			3,
			true,
			EXPIRY_MS
		));
		assert_eq!(pallet_identity::KycAttestations::<Runtime>::get(charlie())[0].level, 3);
	});
}

#[test]
fn approved_app_writes_certified_kyc() {
	new_ext().execute_with(|| {
		let company: frame_support::BoundedVec<u8, _> = b"Emunify".to_vec().try_into().unwrap();
		assert_ok!(Identity::register_app(RuntimeOrigin::signed(bob()), company));
		let expires_at = START_MS + 3_600_000;
		let consent = MultiSignature::Sr25519(
			Sr25519Keyring::Charlie.pair().sign(
				&pallet_identity::Pallet::<Runtime>::attester_consent_payload(
					0,
					&bob(),
					&charlie(),
					expires_at,
				),
			),
		);
		assert_ok!(Identity::set_app_attester(
			RuntimeOrigin::signed(bob()),
			0,
			charlie(),
			expires_at,
			consent
		));
		assert_ok!(Identity::set_app_status(RuntimeOrigin::root(), 0, AppStatus::Approved));
		assert_ok!(Identity::set_app_kyb(RuntimeOrigin::root(), 0, KybStatus::Approved));
		assert_ok!(Identity::set_app_identity_attester_approved(RuntimeOrigin::root(), 0, true));
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(charlie()),
			bob(),
			2,
			true,
			EXPIRY_MS
		));
		assert!(pallet_identity::KycAttestations::<Runtime>::get(bob())[0].certified_zooz);
	});
}

#[test]
fn holder_can_erase_kyc() {
	new_ext().execute_with(|| {
		assert_ok!(Identity::attest_kyc(
			RuntimeOrigin::signed(alice()),
			bob(),
			3,
			true,
			EXPIRY_MS
		));
		assert_noop!(
			Identity::erase_kyc(RuntimeOrigin::signed(charlie())),
			pallet_identity::Error::<Runtime>::UnknownKyc
		);
		assert_ok!(Identity::erase_kyc(RuntimeOrigin::signed(bob())));
		assert!(pallet_identity::KycAttestations::<Runtime>::get(bob()).is_empty());
	});
}
