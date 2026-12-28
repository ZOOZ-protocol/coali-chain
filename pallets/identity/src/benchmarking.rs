//! Benchmarks of identity calls added or changed for runtime 217.

use super::*;
use frame_benchmarking::v2::*;
use frame_support::{
	traits::{fungible::Mutate, Get},
	BoundedVec,
};
use frame_system::RawOrigin;
use sp_core::{crypto::KeyTypeId, sr25519};
use sp_runtime::traits::{IdentifyAccount, Saturating, SaturatedConversion};

const KEY: KeyTypeId = KeyTypeId(*b"idbn");

fn fund<T: Config>(who: &T::AccountId) {
	let amount = T::AppDeposit::get().saturating_mul(1_000u32.saturated_into());
	let _ = T::Currency::set_balance(who, amount);
}

fn key<T: Config>() -> (sr25519::Public, T::AccountId)
where
	T::Signer: From<sr25519::Public>,
{
	let public = sp_io::crypto::sr25519_generate(KEY, None);
	(public, T::Signer::from(public).into_account())
}

fn sign<T: Config>(public: &sr25519::Public, msg: &[u8]) -> T::Signature
where
	T::Signature: From<sr25519::Signature>,
{
	sp_io::crypto::sr25519_sign(KEY, public, msg).expect("key in keystore").into()
}

fn company<T: Config>() -> BoundedVec<u8, T::MaxCompanyLen> {
	b"Bench Co".to_vec().try_into().expect("company")
}

fn open_app<T: Config>(owner: &T::AccountId) -> u32 {
	fund::<T>(owner);
	let app_id = NextAppId::<T>::get();
	Pallet::<T>::register_app(RawOrigin::Signed(owner.clone()).into(), company::<T>())
		.expect("registered");
	app_id
}

fn store_kyc<T: Config>(kyc: &T::AccountId, records: alloc::vec::Vec<KycRecord<T::AccountId>>) {
	let n = records.len() as u32;
	let list: BoundedVec<_, T::MaxAttestationsPerAddress> = records.try_into().expect("kyc list");
	KycAttestations::<T>::insert(kyc, list);
	NextAttestationId::<T>::insert(kyc, n);
}

fn inactive_app_record<T: Config>(
	owner_tag: &'static str,
	i: u32,
	attestation_id: u32,
	expires_at: u64,
) -> KycRecord<T::AccountId>
where
	T::Signer: From<sr25519::Public>,
	T::Signature: From<sr25519::Signature>,
{
	let owner: T::AccountId = account(owner_tag, i, 0);
	let app_id = open_app::<T>(&owner);
	let attester = bind::<T>(&owner, app_id);
	Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, AppStatus::Approved).unwrap();
	Pallet::<T>::set_app_identity_attester_approved(RawOrigin::Root.into(), app_id, true).unwrap();
	Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, AppStatus::Suspended).unwrap();
	KycRecord {
		attestation_id,
		level: 2,
		over_18: true,
		attester,
		attested_at: Pallet::<T>::now(),
		expires_at,
		certified_zooz: true,
		app_id: Some(app_id),
	}
}

fn bind<T: Config>(owner: &T::AccountId, app_id: u32) -> T::AccountId
where
	T::Signer: From<sr25519::Public>,
	T::Signature: From<sr25519::Signature>,
{
	let (public, attester) = key::<T>();
	let expires_at = Pallet::<T>::now().saturating_add(3_600_000);
	let payload = Pallet::<T>::attester_consent_payload(app_id, owner, &attester, expires_at);
	let signature = sign::<T>(&public, &payload);
	Pallet::<T>::set_app_attester(
		RawOrigin::Signed(owner.clone()).into(),
		app_id,
		attester.clone(),
		expires_at,
		signature,
	)
	.expect("bound");
	attester
}

#[benchmarks(where T::Signer: From<sr25519::Public>, T::Signature: From<sr25519::Signature>)]
mod benchmarks {
	use super::*;

	#[benchmark]
	fn register_app() {
		let caller: T::AccountId = whitelisted_caller();
		fund::<T>(&caller);
		#[extrinsic_call]
		_(RawOrigin::Signed(caller), company::<T>());
		assert_eq!(NextAppId::<T>::get(), 1);
	}

	#[benchmark]
	fn set_app_attester() {
		let owner: T::AccountId = whitelisted_caller();
		let app_id = open_app::<T>(&owner);
		let (public, attester) = key::<T>();
		let expires_at = Pallet::<T>::now().saturating_add(3_600_000);
		let payload = Pallet::<T>::attester_consent_payload(app_id, &owner, &attester, expires_at);
		let signature = sign::<T>(&public, &payload);
		#[extrinsic_call]
		_(RawOrigin::Signed(owner), app_id, attester.clone(), expires_at, signature);
		assert_eq!(AppOfAttester::<T>::get(&attester), Some(app_id));
	}

	#[benchmark]
	fn set_app_status() {
		let owner: T::AccountId = account("owner", 0, 0);
		let app_id = open_app::<T>(&owner);
		#[extrinsic_call]
		_(RawOrigin::Root, app_id, AppStatus::Approved);
		assert_eq!(Apps::<T>::get(app_id).map(|a| a.status), Some(AppStatus::Approved));
	}

	#[benchmark]
	fn set_app_kyb() {
		let owner: T::AccountId = account("owner", 0, 0);
		let app_id = open_app::<T>(&owner);
		#[extrinsic_call]
		_(RawOrigin::Root, app_id, KybStatus::Approved);
		assert_eq!(Apps::<T>::get(app_id).map(|a| a.kyb), Some(KybStatus::Approved));
	}

	#[benchmark]
	fn set_app_identity_attester_approved() {
		let owner: T::AccountId = account("owner", 0, 0);
		let app_id = open_app::<T>(&owner);
		let _ = bind::<T>(&owner, app_id);
		Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, AppStatus::Approved).unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, app_id, true);
		assert_eq!(Apps::<T>::get(app_id).map(|a| a.identity_attester_approved), Some(true));
	}

	#[benchmark]
	fn attest_kyc() {
		let attester: T::AccountId = whitelisted_caller();
		T::BenchmarkHelper::allow_identity_attester(&attester);
		let kyc: T::AccountId = account("kyc", 0, 0);
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		// 16 records: 8 inactive app KYC (each re-reads the app) and 8 live ones.
		// Inserted directly: `attest_kyc` itself drops suspended records.
		let mut records = alloc::vec::Vec::new();
		for i in 0..8u32 {
			records.push(inactive_app_record::<T>("own", i, i, expires_at));
		}
		for i in 0..8u32 {
			let other: T::AccountId = account("found", i, 0);
			T::BenchmarkHelper::allow_identity_attester(&other);
			records.push(KycRecord {
				attestation_id: 8 + i,
				level: 3,
				over_18: true,
				attester: other,
				attested_at: Pallet::<T>::now(),
				expires_at,
				certified_zooz: true,
				app_id: None,
			});
		}
		store_kyc::<T>(&kyc, records);
		assert_eq!(KycAttestations::<T>::get(&kyc).len(), 16);
		#[extrinsic_call]
		_(RawOrigin::Signed(attester), kyc.clone(), 3, true, expires_at);
		assert_eq!(KycAttestations::<T>::get(&kyc).len(), 9);
	}

	#[benchmark]
	fn revoke_kyc() {
		let attester: T::AccountId = whitelisted_caller();
		T::BenchmarkHelper::allow_identity_attester(&attester);
		let kyc: T::AccountId = account("kyc", 0, 0);
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		Pallet::<T>::attest_kyc(RawOrigin::Signed(attester.clone()).into(), kyc.clone(), 3, true, expires_at)
			.unwrap();
		#[extrinsic_call]
		_(RawOrigin::Signed(attester), kyc.clone(), 0);
		assert!(KycAttestations::<T>::get(&kyc).is_empty());
	}

	#[benchmark]
	fn force_revoke_kyc() {
		let attester: T::AccountId = account("attester", 0, 0);
		T::BenchmarkHelper::allow_identity_attester(&attester);
		let kyc: T::AccountId = account("kyc", 0, 0);
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		Pallet::<T>::attest_kyc(RawOrigin::Signed(attester).into(), kyc.clone(), 3, true, expires_at).unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, kyc.clone(), 0);
		assert!(KycAttestations::<T>::get(&kyc).is_empty());
	}

	#[benchmark]
	fn erase_kyc() {
		let attester: T::AccountId = account("attester", 0, 0);
		T::BenchmarkHelper::allow_identity_attester(&attester);
		let kyc: T::AccountId = whitelisted_caller();
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		Pallet::<T>::attest_kyc(RawOrigin::Signed(attester).into(), kyc.clone(), 3, true, expires_at).unwrap();
		#[extrinsic_call]
		_(RawOrigin::Signed(kyc.clone()));
		assert!(KycAttestations::<T>::get(&kyc).is_empty());
	}

	#[benchmark]
	fn expire_kyc() {
		let attester: T::AccountId = account("attester", 0, 0);
		let kyc: T::AccountId = account("kyc", 0, 0);
		let now = Pallet::<T>::now();
		let record = KycRecord {
			attestation_id: 0,
			level: 3,
			over_18: true,
			attester,
			attested_at: now.saturating_sub(1),
			expires_at: now,
			certified_zooz: true,
			app_id: None,
		};
		KycAttestations::<T>::insert(&kyc, BoundedVec::truncate_from(alloc::vec![record]));
		#[extrinsic_call]
		_(RawOrigin::Signed(account("anyone", 0, 0)), kyc.clone(), 0);
		assert!(KycAttestations::<T>::get(&kyc).is_empty());
	}

	#[benchmark]
	fn close_app() {
		let owner: T::AccountId = whitelisted_caller();
		let app_id = open_app::<T>(&owner);
		#[extrinsic_call]
		_(RawOrigin::Signed(owner), app_id);
		assert!(Apps::<T>::get(app_id).is_none());
	}

	#[benchmark]
	fn release_app_attester() {
		let owner: T::AccountId = account("owner", 0, 0);
		let app_id = open_app::<T>(&owner);
		let attester = bind::<T>(&owner, app_id);
		#[extrinsic_call]
		_(RawOrigin::Root, attester.clone());
		assert!(AppOfAttester::<T>::get(&attester).is_none());
	}

	#[benchmark]
	fn purge_suspended_kyc() {
		let kyc: T::AccountId = account("kyc", 0, 0);
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		let mut records = alloc::vec::Vec::new();
		for i in 0..16u32 {
			records.push(inactive_app_record::<T>("pown", i, i, expires_at));
		}
		store_kyc::<T>(&kyc, records);
		assert_eq!(KycAttestations::<T>::get(&kyc).len(), 16);
		#[extrinsic_call]
		_(RawOrigin::Root, kyc.clone());
		assert!(KycAttestations::<T>::get(&kyc).is_empty());
	}

	#[benchmark]
	fn set_app_deposit() {
		#[extrinsic_call]
		_(RawOrigin::Root, T::AppDeposit::get());
	}

	#[benchmark]
	fn approve_kyc_gateway() {
		let key: T::AccountId = account("gateway", 1, 0);
		let name: BoundedVec<u8, T::MaxGatewayNameLen> = b"ZOOZ".to_vec().try_into().unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, 1, key, name, 1);
		assert!(KycGateways::<T>::contains_key(1));
	}

	#[benchmark]
	fn set_kyc_gateway_key() {
		let key: T::AccountId = account("gateway", 1, 0);
		let name: BoundedVec<u8, T::MaxGatewayNameLen> = b"ZOOZ".to_vec().try_into().unwrap();
		Pallet::<T>::approve_kyc_gateway(RawOrigin::Root.into(), 1, key, name, 1).unwrap();
		let next: T::AccountId = account("gateway", 2, 0);
		#[extrinsic_call]
		_(RawOrigin::Root, 1, next.clone());
		assert_eq!(KycGateways::<T>::get(1).map(|g| g.key), Some(next));
	}

	#[benchmark]
	fn withdraw_kyc_gateway() {
		let key: T::AccountId = account("gateway", 1, 0);
		let name: BoundedVec<u8, T::MaxGatewayNameLen> = b"ZOOZ".to_vec().try_into().unwrap();
		Pallet::<T>::approve_kyc_gateway(RawOrigin::Root.into(), 1, key, name, 1).unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, 1);
		assert_eq!(KycGateways::<T>::get(1).map(|g| g.approved), Some(false));
	}

	#[benchmark]
	fn certify_app_person_sign() {
		let attester: T::AccountId = account("app", 0, 0);
		let version: BoundedVec<u8, T::MaxAppVersionLen> = b"1.0".to_vec().try_into().unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, attester.clone(), version, 1, 2);
		assert!(AppPersonSignCerts::<T>::contains_key(&attester));
	}

	#[benchmark]
	fn withdraw_app_person_sign() {
		let attester: T::AccountId = account("app", 0, 0);
		let version: BoundedVec<u8, T::MaxAppVersionLen> = b"1.0".to_vec().try_into().unwrap();
		Pallet::<T>::certify_app_person_sign(RawOrigin::Root.into(), attester.clone(), version, 1, 2).unwrap();
		#[extrinsic_call]
		_(RawOrigin::Root, attester.clone());
		assert!(!AppPersonSignCerts::<T>::contains_key(&attester));
	}

	impl_benchmark_test_suite!(Pallet, crate::mock::new_test_ext(), crate::mock::Test);
}
