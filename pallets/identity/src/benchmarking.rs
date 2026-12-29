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

/// Gateway key that later became an app attester. The KYC was written while the
/// key was only a gateway, so `app_id` is `None` and the walk re-reads
/// `AppOfAttester` and `Apps`.
fn dual_role_gateway_record<T: Config>(
	owner_tag: &'static str,
	i: u32,
	gateway_id: u32,
	attestation_id: u32,
	expires_at: u64,
	status: AppStatus,
) -> KycRecord<T::AccountId>
where
	T::Signer: From<sr25519::Public>,
	T::Signature: From<sr25519::Signature>,
{
	let (public, gw) = key::<T>();
	let name: BoundedVec<u8, T::MaxGatewayNameLen> = alloc::vec![b'g'].try_into().unwrap();
	Pallet::<T>::approve_kyc_gateway(RawOrigin::Root.into(), gateway_id, gw.clone(), name, 1)
		.expect("gateway");
	let owner: T::AccountId = account(owner_tag, i, 0);
	let app_id = open_app::<T>(&owner);
	let consent_exp = Pallet::<T>::now().saturating_add(3_600_000);
	let payload = Pallet::<T>::attester_consent_payload(app_id, &owner, &gw, consent_exp);
	let signature = sign::<T>(&public, &payload);
	Pallet::<T>::set_app_attester(
		RawOrigin::Signed(owner).into(),
		app_id,
		gw.clone(),
		consent_exp,
		signature,
	)
	.expect("bound");
	if status == AppStatus::Approved {
		Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, AppStatus::Approved).unwrap();
		Pallet::<T>::set_app_identity_attester_approved(RawOrigin::Root.into(), app_id, true).unwrap();
	} else {
		Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, status).unwrap();
	}
	KycRecord {
		attestation_id,
		level: 3,
		over_18: true,
		attester: gw,
		attested_at: Pallet::<T>::now(),
		expires_at,
		certified_zooz: true,
		app_id: None,
	}
}

fn bind_caller_as_gateway_and_app<T: Config>(
	public: &sr25519::Public,
	attester: &T::AccountId,
	gateway_id: u32,
) where
	T::Signer: From<sr25519::Public>,
	T::Signature: From<sr25519::Signature>,
{
	let name: BoundedVec<u8, T::MaxGatewayNameLen> = alloc::vec![b'c'].try_into().unwrap();
	Pallet::<T>::approve_kyc_gateway(RawOrigin::Root.into(), gateway_id, attester.clone(), name, 1)
		.expect("caller gateway");
	let owner: T::AccountId = account("cown", 0, 0);
	let app_id = open_app::<T>(&owner);
	let consent_exp = Pallet::<T>::now().saturating_add(3_600_000);
	let payload = Pallet::<T>::attester_consent_payload(app_id, &owner, attester, consent_exp);
	let signature = sign::<T>(public, &payload);
	Pallet::<T>::set_app_attester(
		RawOrigin::Signed(owner).into(),
		app_id,
		attester.clone(),
		consent_exp,
		signature,
	)
	.expect("caller bound");
	Pallet::<T>::set_app_status(RawOrigin::Root.into(), app_id, AppStatus::Approved).unwrap();
	Pallet::<T>::set_app_identity_attester_approved(RawOrigin::Root.into(), app_id, true).unwrap();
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
		// Caller is a gateway key that is also an app attester.
		let (public, attester) = key::<T>();
		bind_caller_as_gateway_and_app::<T>(&public, &attester, 16);
		let kyc: T::AccountId = account("kyc", 0, 0);
		let expires_at = Pallet::<T>::now().saturating_add(86_400_000);
		// 15 live records written while each key was only a gateway (`app_id` None),
		// then bound as an app attester. `record_inactive` re-reads AppOfAttester and Apps.
		let mut records = alloc::vec::Vec::new();
		for i in 0..15u32 {
			records.push(dual_role_gateway_record::<T>(
				"gown",
				i,
				i + 1,
				i,
				expires_at,
				AppStatus::Approved,
			));
		}
		store_kyc::<T>(&kyc, records);
		assert_eq!(KycAttestations::<T>::get(&kyc).len(), 15);
		#[extrinsic_call]
		_(RawOrigin::Signed(attester), kyc.clone(), 3, true, expires_at);
		assert_eq!(KycAttestations::<T>::get(&kyc).len(), 16);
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
		// Real inactive state: 16 records written with `app_id` None, then each
		// gateway key bound to a suspended app. Each retain reads AppOfAttester and Apps.
		let mut records = alloc::vec::Vec::new();
		for i in 0..16u32 {
			records.push(dual_role_gateway_record::<T>(
				"pown",
				i,
				i + 1,
				i,
				expires_at,
				AppStatus::Suspended,
			));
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
