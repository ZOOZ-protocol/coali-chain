//! Identity v2 and the app registry.
//!
//! KYC is written on a dedicated sub-address, never on the person's real wallet.
//! Runtime 217: the chain stores neither the person code nor the person's country.
//! Anti-duplicate is done off chain by the ZOOZ gateway. The old yes/no
//! `proofOfTrust.attest_identity` path is left unchanged.
//! Validator selection still uses `VerifiedTrust` until a later Lev go.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub use pallet::*;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;

use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use frame_support::pallet_prelude::*;
use scale_info::TypeInfo;
use sp_runtime::traits::{IdentifyAccount, Verify};

/// Domain separator for the attester consent signature on `set_app_attester`.
/// v2 adds the attester nonce and an expiry so a released consent cannot be reused.
pub const ATTESTER_CONSENT_CONTEXT: &[u8] = b"zooz/identity/attester/v2";
/// Longest consent lifetime from chain time.
pub const ATTESTER_CONSENT_TTL_MS: u64 = 86_400_000;

#[derive(
	Clone, Copy, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub enum AppStatus {
	Open,
	Approved,
	Suspended,
}

#[derive(
	Clone, Copy, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen,
)]
pub enum KybStatus {
	None,
	Pending,
	Approved,
	Rejected,
}

#[derive(Clone, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen)]
#[scale_info(skip_type_params(MaxCompanyLen))]
pub struct AppInfo<AccountId, MaxCompanyLen: Get<u32>, Balance> {
	pub owner: AccountId,
	pub company: BoundedVec<u8, MaxCompanyLen>,
	pub status: AppStatus,
	pub kyb: KybStatus,
	pub identity_attester_approved: bool,
	pub attester: Option<AccountId>,
	/// True while the `register_app` deposit is still reserved on the owner.
	pub deposit_held: bool,
	/// Amount held at registration. Close releases this amount, not the current setting.
	pub deposit: Balance,
}

/// One KYC attestation. No country and no person code.
#[derive(Clone, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen)]
pub struct KycRecord<AccountId> {
	pub attestation_id: u32,
	pub level: u8,
	pub over_18: bool,
	pub attester: AccountId,
	pub attested_at: u64,
	pub expires_at: u64,
	/// Snapshot at write time. Readers must use [`Pallet::active_attestations`].
	pub certified_zooz: bool,
	/// App that wrote this record. `None` for a foundation identity attester.
	pub app_id: Option<u32>,
}

/// Anti-duplicate declaration of an approved KYC gateway.
pub const ANTI_DUP_NONE: u8 = 0;
pub const ANTI_DUP_ZOOZ: u8 = 1;
pub const ANTI_DUP_INDEPENDENT: u8 = 2;

/// Approved KYC gateway. Id `0` is reserved: no gateway.
#[derive(Clone, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen)]
#[scale_info(skip_type_params(MaxNameLen))]
pub struct KycGateway<AccountId, MaxNameLen: Get<u32>> {
	pub id: u32,
	pub key: AccountId,
	pub name: BoundedVec<u8, MaxNameLen>,
	pub anti_duplicate: u8,
	pub approved: bool,
}

/// ZOOZ person-sign certification of one app version.
#[derive(Clone, PartialEq, Eq, Debug, Encode, Decode, DecodeWithMemTracking, TypeInfo, MaxEncodedLen)]
#[scale_info(skip_type_params(MaxVersionLen))]
pub struct AppPersonSignCert<MaxVersionLen: Get<u32>> {
	pub version: BoundedVec<u8, MaxVersionLen>,
	pub version_date: u64,
	pub verified_at: u64,
}

#[frame_support::pallet]
pub mod pallet {
	use super::*;
	use frame_support::traits::{
		fungible::{Inspect, Mutate, MutateHold},
		tokens::Precision,
		Contains, UnixTime,
	};
	use frame_system::pallet_prelude::*;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	#[pallet::config]
	pub trait Config: frame_system::Config {
		type AdminOrigin: EnsureOrigin<Self::RuntimeOrigin>;
		/// Current proof-of-trust identity attesters (gateway and approved apps already on chain).
		type IsIdentityAttester: frame_support::traits::Contains<Self::AccountId>;
		type Time: UnixTime;
		type Signature: Verify<Signer = Self::Signer> + Parameter;
		type Signer: IdentifyAccount<AccountId = Self::AccountId>;
		/// Domain separator mixed into the attester consent signature.
		#[pallet::constant]
		type ChainTag: Get<[u8; 8]>;
		#[pallet::constant]
		type MaxCompanyLen: Get<u32>;
		#[pallet::constant]
		type MaxAttestationsPerAddress: Get<u32>;
		/// Uncertified KYC cannot fill the whole list. Certified KYC may still write
		/// after this many uncertified records, up to `MaxAttestationsPerAddress`.
		#[pallet::constant]
		type MaxUncertifiedAttestationsPerAddress: Get<u32>;
		/// Longest KYC lifetime from chain time. Ten years on runtime 217.
		#[pallet::constant]
		type MaxKycDuration: Get<u64>;
		type Currency: Inspect<Self::AccountId>
			+ Mutate<Self::AccountId>
			+ MutateHold<Self::AccountId, Reason = Self::RuntimeHoldReason>;
		type RuntimeHoldReason: From<HoldReason>;
		/// Initial `register_app` deposit. The live amount is [`AppDepositAmount`].
		#[pallet::constant]
		type AppDeposit: Get<<Self::Currency as Inspect<Self::AccountId>>::Balance>;
		#[pallet::constant]
		type MaxGatewayNameLen: Get<u32>;
		#[pallet::constant]
		type MaxAppVersionLen: Get<u32>;
		type BenchmarkHelper: BenchmarkHelper<Self::AccountId>;
	}

	/// Lets a benchmark mark an account as an identity attester.
	pub trait BenchmarkHelper<AccountId> {
		fn allow_identity_attester(who: &AccountId);
	}

	impl<AccountId> BenchmarkHelper<AccountId> for () {
		fn allow_identity_attester(_who: &AccountId) {}
	}

	/// Balance held by `register_app`.
	pub type BalanceOf<T> =
		<<T as Config>::Currency as Inspect<<T as frame_system::Config>::AccountId>>::Balance;

	#[pallet::composite_enum]
	pub enum HoldReason {
		/// Caution held while a registered app still exists.
		AppRegistration,
	}

	#[pallet::storage]
	pub type NextAppId<T: Config> = StorageValue<_, u32, ValueQuery>;

	#[pallet::storage]
	pub type Apps<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		u32,
		AppInfo<T::AccountId, T::MaxCompanyLen, BalanceOf<T>>,
		OptionQuery,
	>;

	#[pallet::type_value]
	pub fn DefaultAppDeposit<T: Config>() -> BalanceOf<T> {
		T::AppDeposit::get()
	}

	/// Live `register_app` deposit. Starts at [`Config::AppDeposit`]. Foundation may change it.
	#[pallet::storage]
	pub type AppDepositAmount<T: Config> =
		StorageValue<_, BalanceOf<T>, ValueQuery, DefaultAppDeposit<T>>;

	/// App attester account -> app id.
	#[pallet::storage]
	pub type AppOfAttester<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, OptionQuery>;

	/// KYC sub-address -> bounded list of attestations. No country in the key.
	#[pallet::storage]
	pub type KycAttestations<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		T::AccountId,
		BoundedVec<KycRecord<T::AccountId>, T::MaxAttestationsPerAddress>,
		ValueQuery,
	>;

	/// Next attestation id on one KYC sub-address.
	#[pallet::storage]
	pub type NextAttestationId<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// Next consent nonce for one attester. Incremented on every successful bind
	/// and on `release_app_attester`, so an old signature cannot be reused.
	#[pallet::storage]
	pub type AttesterConsentNonce<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, ValueQuery>;

	/// Approved KYC gateways. Id `0` is never stored.
	#[pallet::storage]
	pub type KycGateways<T: Config> = StorageMap<
		_,
		Twox64Concat,
		u32,
		KycGateway<T::AccountId, T::MaxGatewayNameLen>,
		OptionQuery,
	>;

	/// Current signing key of an approved gateway -> gateway id.
	#[pallet::storage]
	pub type GatewayOfKey<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, u32, OptionQuery>;

	/// Person-sign certification of a ledger attester, tied to one app version.
	#[pallet::storage]
	pub type AppPersonSignCerts<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		T::AccountId,
		AppPersonSignCert<T::MaxAppVersionLen>,
		OptionQuery,
	>;

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		AppRegistered { app_id: u32, owner: T::AccountId },
		AppAttesterSet { app_id: u32, attester: T::AccountId },
		AppAttesterReleased { app_id: u32, attester: T::AccountId },
		AppStatusSet { app_id: u32, status: AppStatus },
		AppKybSet { app_id: u32, kyb: KybStatus },
		AppIdentityAttesterApprovalSet { app_id: u32, approved: bool },
		AppClosed { app_id: u32, owner: T::AccountId },
		AppDepositRefunded { app_id: u32, owner: T::AccountId },
		AppDepositKept { app_id: u32, owner: T::AccountId },
		AppDepositSet { amount: BalanceOf<T> },
		KycAttested {
			kyc_address: T::AccountId,
			attestation_id: u32,
			level: u8,
			over_18: bool,
			attester: T::AccountId,
			expires_at: u64,
			certified_zooz: bool,
		},
		KycRevoked {
			kyc_address: T::AccountId,
			attestation_id: u32,
			attester: T::AccountId,
		},
		KycErased { kyc_address: T::AccountId },
		KycExpired { kyc_address: T::AccountId, attestation_id: u32 },
		KycPurged { kyc_address: T::AccountId, attestation_id: u32, attester: T::AccountId },
		KycGatewayApproved { id: u32, key: T::AccountId, anti_duplicate: u8 },
		KycGatewayKeySet { id: u32, key: T::AccountId },
		KycGatewayWithdrawn { id: u32 },
		AppPersonSignCertified {
			attester: T::AccountId,
			version_date: u64,
			verified_at: u64,
		},
		AppPersonSignWithdrawn { attester: T::AccountId },
	}

	#[pallet::error]
	pub enum Error<T> {
		BadLevel,
		BadExpiry,
		NotAttester,
		NotAppOwner,
		UnknownApp,
		AppSuspended,
		AttesterTaken,
		TooManyAttestations,
		TooManyUncertifiedAttestations,
		InsufficientDeposit,
		UnknownKyc,
		NotKycAttester,
		NotExpired,
		BadAttesterSignature,
		FoundationAttester,
		UnknownAttester,
		NothingToPurge,
		ConsentExpired,
		BadGatewayId,
		BadGatewayName,
		BadAntiDuplicate,
		GatewayExists,
		UnknownGateway,
		GatewayKeyTaken,
		BadAppVersion,
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		#[pallet::call_index(0)]
		#[pallet::weight(Weight::from_parts(135_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(3, 3)))]
		pub fn register_app(
			origin: OriginFor<T>,
			company: BoundedVec<u8, T::MaxCompanyLen>,
		) -> DispatchResult {
			let owner = ensure_signed(origin)?;
			let deposit = AppDepositAmount::<T>::get();
			T::Currency::hold(
				&T::RuntimeHoldReason::from(HoldReason::AppRegistration),
				&owner,
				deposit,
			)
			.map_err(|_| Error::<T>::InsufficientDeposit)?;
			let app_id = NextAppId::<T>::get();
			NextAppId::<T>::put(app_id.saturating_add(1));
			Apps::<T>::insert(
				app_id,
				AppInfo {
					owner: owner.clone(),
					company,
					status: AppStatus::Open,
					kyb: KybStatus::None,
					identity_attester_approved: false,
					attester: None,
					deposit_held: true,
					deposit,
				},
			);
			Self::deposit_event(Event::AppRegistered { app_id, owner });
			Ok(())
		}

		#[pallet::call_index(1)]
		#[pallet::weight(Weight::from_parts(189_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(5, 3)))]
		pub fn set_app_attester(
			origin: OriginFor<T>,
			app_id: u32,
			attester: T::AccountId,
			expires_at: u64,
			attester_signature: T::Signature,
		) -> DispatchResult {
			let who = ensure_signed(origin)?;
			ensure!(
				!T::IsIdentityAttester::contains(&attester),
				Error::<T>::FoundationAttester
			);
			let now = Self::now();
			ensure!(expires_at > now, Error::<T>::ConsentExpired);
			ensure!(
				expires_at <= now.saturating_add(ATTESTER_CONSENT_TTL_MS),
				Error::<T>::ConsentExpired
			);
			let payload = Self::attester_consent_payload(app_id, &who, &attester, expires_at);
			ensure!(
				attester_signature.verify(&payload[..], &attester),
				Error::<T>::BadAttesterSignature
			);
			let mut dropped_approval = false;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				ensure!(app.owner == who, Error::<T>::NotAppOwner);
				ensure!(app.status != AppStatus::Suspended, Error::<T>::AppSuspended);
				if let Some(existing) = AppOfAttester::<T>::get(&attester) {
					ensure!(existing == app_id, Error::<T>::AttesterTaken);
				}
				let changed = app.attester.as_ref() != Some(&attester);
				if let Some(old) = app.attester.take() {
					AppOfAttester::<T>::remove(&old);
				}
				AppOfAttester::<T>::insert(&attester, app_id);
				app.attester = Some(attester.clone());
				if changed && app.identity_attester_approved {
					app.identity_attester_approved = false;
					dropped_approval = true;
				}
				Ok::<_, DispatchError>(())
			})?;
			AttesterConsentNonce::<T>::mutate(&attester, |n| *n = n.saturating_add(1));
			Self::deposit_event(Event::AppAttesterSet { app_id, attester });
			if dropped_approval {
				Self::deposit_event(Event::AppIdentityAttesterApprovalSet { app_id, approved: false });
			}
			Ok(())
		}

		#[pallet::call_index(2)]
		#[pallet::weight(Weight::from_parts(30_000_000, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn set_app_status(origin: OriginFor<T>, app_id: u32, status: AppStatus) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				app.status = status;
				Ok::<_, Error<T>>(())
			})?;
			Self::deposit_event(Event::AppStatusSet { app_id, status });
			Ok(())
		}

		#[pallet::call_index(3)]
		#[pallet::weight(Weight::from_parts(30_000_000, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn set_app_kyb(origin: OriginFor<T>, app_id: u32, kyb: KybStatus) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				app.kyb = kyb;
				Ok::<_, Error<T>>(())
			})?;
			Self::deposit_event(Event::AppKybSet { app_id, kyb });
			Ok(())
		}

		#[pallet::call_index(4)]
		#[pallet::weight(Weight::from_parts(27_000_000, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn set_app_identity_attester_approved(
			origin: OriginFor<T>,
			app_id: u32,
			approved: bool,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				app.identity_attester_approved = approved;
				Ok::<_, Error<T>>(())
			})?;
			Self::deposit_event(Event::AppIdentityAttesterApprovalSet { app_id, approved });
			Ok(())
		}

		/// Append one KYC attestation on `kyc_address`. Does not touch the real wallet
		/// and does not write `proofOfTrust.Verified`. The chain does not check duplicates.
		/// A new write from the same app replaces that app's previous attestation.
		#[pallet::call_index(5)]
		#[pallet::weight(Weight::from_parts(744_000_000, 5_475).saturating_add(T::DbWeight::get().reads_writes(37, 2)))]
		pub fn attest_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			level: u8,
			over_18: bool,
			expires_at: u64,
		) -> DispatchResult {
			let attester = ensure_signed(origin)?;
			ensure!((1..=3).contains(&level), Error::<T>::BadLevel);
			let now = Self::now();
			ensure!(expires_at > now, Error::<T>::BadExpiry);
			ensure!(
				expires_at <= now.saturating_add(T::MaxKycDuration::get()),
				Error::<T>::BadExpiry
			);
			let certified_zooz = Self::attester_certified(&attester)?;
			let app_id = AppOfAttester::<T>::get(&attester);
			Self::drop_suspended_records(&kyc_address);
			Self::drop_same_issuer(&kyc_address, &attester, app_id);
			let attestation_id = NextAttestationId::<T>::get(&kyc_address);
			KycAttestations::<T>::try_mutate(&kyc_address, |list| {
				if !certified_zooz {
					let uncertified = list
						.iter()
						.filter(|record| Self::occupies_slot(record) && !Self::live_certified(record))
						.count() as u32;
					ensure!(
						uncertified < T::MaxUncertifiedAttestationsPerAddress::get(),
						Error::<T>::TooManyUncertifiedAttestations
					);
				}
				let occupying = list.iter().filter(|record| Self::occupies_slot(record)).count() as u32;
				ensure!(
					occupying < T::MaxAttestationsPerAddress::get(),
					Error::<T>::TooManyAttestations
				);
				list.try_push(KycRecord {
					attestation_id,
					level,
					over_18,
					attester: attester.clone(),
					attested_at: now,
					expires_at,
					certified_zooz,
					app_id,
				})
				.map_err(|_| Error::<T>::TooManyAttestations)
			})?;
			NextAttestationId::<T>::insert(&kyc_address, attestation_id.saturating_add(1));
			Self::deposit_event(Event::KycAttested {
				kyc_address,
				attestation_id,
				level,
				over_18,
				attester,
				expires_at,
				certified_zooz,
			});
			Ok(())
		}

		/// The attester who wrote the attestation may revoke it, including after
		/// the app is suspended. After a key rotation, the attester now in place
		/// for the same app, or the current foundation gateway, may revoke the
		/// record written by the replaced key.
		#[pallet::call_index(6)]
		#[pallet::weight(Weight::from_parts(57_000_000, 3_000).saturating_add(T::DbWeight::get().reads_writes(2, 1)))]
		pub fn revoke_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			attestation_id: u32,
		) -> DispatchResult {
			let attester = ensure_signed(origin)?;
			ensure!(Self::attester_may_revoke(&attester), Error::<T>::NotAttester);
			let record = Self::find_record(&kyc_address, attestation_id)?;
			ensure!(Self::may_revoke_record(&attester, &record), Error::<T>::NotKycAttester);
			Self::remove_attestation(&kyc_address, attestation_id);
			Self::deposit_event(Event::KycRevoked { kyc_address, attestation_id, attester });
			Ok(())
		}

		#[pallet::call_index(7)]
		#[pallet::weight(Weight::from_parts(42_000_000, 3_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn force_revoke_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			attestation_id: u32,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			let record = Self::find_record(&kyc_address, attestation_id)?;
			Self::remove_attestation(&kyc_address, attestation_id);
			Self::deposit_event(Event::KycRevoked {
				attester: record.attester,
				kyc_address,
				attestation_id,
			});
			Ok(())
		}

		/// The KYC sub-address holder erases every attestation on that address.
		/// Votes and trusts already written stay; they are not linked back here.
		#[pallet::call_index(8)]
		#[pallet::weight(Weight::from_parts(30_000_000, 3_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn erase_kyc(origin: OriginFor<T>) -> DispatchResult {
			let kyc_address = ensure_signed(origin)?;
			ensure!(!KycAttestations::<T>::get(&kyc_address).is_empty(), Error::<T>::UnknownKyc);
			KycAttestations::<T>::remove(&kyc_address);
			// Keep NextAttestationId: ids never restart, even after erasure.
			Self::deposit_event(Event::KycErased { kyc_address });
			Ok(())
		}

		/// Anyone may drop an attestation whose document expiry has passed.
		#[pallet::call_index(9)]
		#[pallet::weight(Weight::from_parts(60_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 1)))]
		pub fn expire_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			attestation_id: u32,
		) -> DispatchResult {
			ensure_signed(origin)?;
			let record = Self::find_record(&kyc_address, attestation_id)?;
			ensure!(Self::now() >= record.expires_at, Error::<T>::NotExpired);
			Self::remove_attestation(&kyc_address, attestation_id);
			Self::deposit_event(Event::KycExpired { kyc_address, attestation_id });
			Ok(())
		}

		/// The owner closes the app. A suspended app cannot close: its caution stays
		/// held on the still-open record. Certification does not return the deposit.
		/// KYC written by this app stay on chain, occupy no slot, and can be purged.
		#[pallet::call_index(10)]
		#[pallet::weight(Weight::from_parts(129_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 2)))]
		pub fn close_app(origin: OriginFor<T>, app_id: u32) -> DispatchResult {
			let who = ensure_signed(origin)?;
			let app = Apps::<T>::get(app_id).ok_or(Error::<T>::UnknownApp)?;
			ensure!(app.owner == who, Error::<T>::NotAppOwner);
			ensure!(app.status != AppStatus::Suspended, Error::<T>::AppSuspended);
			if app.deposit_held {
				Self::release_deposit(app_id, &app)?;
			}
			if let Some(attester) = app.attester {
				AppOfAttester::<T>::remove(&attester);
			}
			Apps::<T>::remove(app_id);
			Self::deposit_event(Event::AppClosed { app_id, owner: who });
			Ok(())
		}

		/// Foundation frees an attester address, including after a squat or a suspension.
		#[pallet::call_index(11)]
		#[pallet::weight(Weight::from_parts(51_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(3, 3)))]
		pub fn release_app_attester(origin: OriginFor<T>, attester: T::AccountId) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			let app_id = AppOfAttester::<T>::take(&attester).ok_or(Error::<T>::UnknownAttester)?;
			Apps::<T>::mutate(app_id, |maybe| {
				if let Some(app) = maybe {
					if app.attester.as_ref() == Some(&attester) {
						app.attester = None;
					}
				}
			});
			AttesterConsentNonce::<T>::mutate(&attester, |n| *n = n.saturating_add(1));
			Self::deposit_event(Event::AppAttesterReleased { app_id, attester });
			Ok(())
		}

		/// Foundation removes every KYC on `kyc_address` written by a suspended
		/// or closed app.
		#[pallet::call_index(12)]
		#[pallet::weight(Weight::from_parts(498_000_000, 4_034).saturating_add(T::DbWeight::get().reads_writes(33, 1)))]
		pub fn purge_suspended_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			let mut purged = alloc::vec::Vec::new();
			KycAttestations::<T>::mutate(&kyc_address, |list| {
				list.retain(|record| {
					if Self::record_inactive(record) {
						purged.push((record.attestation_id, record.attester.clone()));
						false
					} else {
						true
					}
				});
			});
			ensure!(!purged.is_empty(), Error::<T>::NothingToPurge);
			if KycAttestations::<T>::get(&kyc_address).is_empty() {
				KycAttestations::<T>::remove(&kyc_address);
			}
			for (attestation_id, attester) in purged {
				Self::deposit_event(Event::KycPurged { kyc_address: kyc_address.clone(), attestation_id, attester });
			}
			Ok(())
		}

		/// Foundation sets the deposit required of apps registered after this call.
		/// Existing apps keep the amount held at their registration.
		#[pallet::call_index(13)]
		#[pallet::weight(Weight::from_parts(15_000_000, 1_000).saturating_add(T::DbWeight::get().writes(1)))]
		pub fn set_app_deposit(origin: OriginFor<T>, amount: BalanceOf<T>) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			AppDepositAmount::<T>::put(amount);
			Self::deposit_event(Event::AppDepositSet { amount });
			Ok(())
		}

		/// Foundation approves a KYC gateway and stores its public name on chain.
		/// Id `0` is reserved. The ZOOZ key is never published to another gateway.
		#[pallet::call_index(14)]
		#[pallet::weight(Weight::from_parts(33_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 2)))]
		pub fn approve_kyc_gateway(
			origin: OriginFor<T>,
			id: u32,
			key: T::AccountId,
			name: BoundedVec<u8, T::MaxGatewayNameLen>,
			anti_duplicate: u8,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(id != 0, Error::<T>::BadGatewayId);
			ensure!(!name.is_empty(), Error::<T>::BadGatewayName);
			ensure!(anti_duplicate <= ANTI_DUP_INDEPENDENT, Error::<T>::BadAntiDuplicate);
			ensure!(!KycGateways::<T>::contains_key(id), Error::<T>::GatewayExists);
			ensure!(!GatewayOfKey::<T>::contains_key(&key), Error::<T>::GatewayKeyTaken);
			GatewayOfKey::<T>::insert(&key, id);
			KycGateways::<T>::insert(
				id,
				KycGateway { id, key: key.clone(), name, anti_duplicate, approved: true },
			);
			Self::deposit_event(Event::KycGatewayApproved { id, key, anti_duplicate });
			Ok(())
		}

		/// Foundation rotates a gateway signing key. The previous key stops issuing tickets.
		#[pallet::call_index(15)]
		#[pallet::weight(Weight::from_parts(45_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 3)))]
		pub fn set_kyc_gateway_key(
			origin: OriginFor<T>,
			id: u32,
			key: T::AccountId,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			let mut gateway = KycGateways::<T>::get(id).ok_or(Error::<T>::UnknownGateway)?;
			ensure!(gateway.approved, Error::<T>::UnknownGateway);
			if gateway.key != key {
				ensure!(!GatewayOfKey::<T>::contains_key(&key), Error::<T>::GatewayKeyTaken);
				GatewayOfKey::<T>::remove(&gateway.key);
				GatewayOfKey::<T>::insert(&key, id);
				gateway.key = key.clone();
				KycGateways::<T>::insert(id, gateway);
			}
			Self::deposit_event(Event::KycGatewayKeySet { id, key });
			Ok(())
		}

		/// Foundation withdraws a gateway. Its later tickets are refused.
		#[pallet::call_index(16)]
		#[pallet::weight(Weight::from_parts(33_000_000, 2_000).saturating_add(T::DbWeight::get().reads_writes(1, 2)))]
		pub fn withdraw_kyc_gateway(origin: OriginFor<T>, id: u32) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			let mut gateway = KycGateways::<T>::get(id).ok_or(Error::<T>::UnknownGateway)?;
			ensure!(gateway.approved, Error::<T>::UnknownGateway);
			gateway.approved = false;
			GatewayOfKey::<T>::remove(&gateway.key);
			KycGateways::<T>::insert(id, gateway);
			Self::deposit_event(Event::KycGatewayWithdrawn { id });
			Ok(())
		}

		/// Foundation certifies that ZOOZ read this app version and that the app
		/// never keeps the user's private key.
		#[pallet::call_index(17)]
		#[pallet::weight(Weight::from_parts(18_000_000, 2_000).saturating_add(T::DbWeight::get().writes(1)))]
		pub fn certify_app_person_sign(
			origin: OriginFor<T>,
			attester: T::AccountId,
			version: BoundedVec<u8, T::MaxAppVersionLen>,
			version_date: u64,
			verified_at: u64,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(!version.is_empty(), Error::<T>::BadAppVersion);
			AppPersonSignCerts::<T>::insert(
				&attester,
				AppPersonSignCert { version, version_date, verified_at },
			);
			Self::deposit_event(Event::AppPersonSignCertified { attester, version_date, verified_at });
			Ok(())
		}

		/// Foundation withdraws the person-sign certification. The third V turns grey.
		#[pallet::call_index(18)]
		#[pallet::weight(Weight::from_parts(18_000_000, 1_000).saturating_add(T::DbWeight::get().writes(1)))]
		pub fn withdraw_app_person_sign(
			origin: OriginFor<T>,
			attester: T::AccountId,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			AppPersonSignCerts::<T>::remove(&attester);
			Self::deposit_event(Event::AppPersonSignWithdrawn { attester });
			Ok(())
		}
	}

	impl<T: Config> Pallet<T> {
		pub fn now() -> u64 {
			T::Time::now().as_millis().min(u64::MAX as u128) as u64
		}

		/// SCALE payload the attester signs to accept `set_app_attester`.
		/// Includes the current consent nonce and the expiry chosen by the attester.
		pub fn attester_consent_payload(
			app_id: u32,
			owner: &T::AccountId,
			attester: &T::AccountId,
			expires_at: u64,
		) -> alloc::vec::Vec<u8> {
			let nonce = AttesterConsentNonce::<T>::get(attester);
			(ATTESTER_CONSENT_CONTEXT, T::ChainTag::get(), app_id, owner, nonce, expires_at).encode()
		}

		/// Non-expired attestations, with `certified_zooz` recomputed from the live app state.
		/// A KYC is certified only if it was written certified, the app is still certified,
		/// and the attester on the record is still the attester in place. A suspended,
		/// unapproved, or closed app reads as uncertified. Closed-app KYC stay listed
		/// until purged, but they occupy no slot.
		pub fn active_attestations(
			kyc_address: &T::AccountId,
		) -> BoundedVec<KycRecord<T::AccountId>, T::MaxAttestationsPerAddress> {
			let now = Self::now();
			let mut active = BoundedVec::default();
			for mut record in KycAttestations::<T>::get(kyc_address) {
				if now < record.expires_at {
					record.certified_zooz = Self::live_certified(&record);
					let _ = active.try_push(record);
				}
			}
			active
		}

		/// `Ok(true)` = certified ZOOZ attester. `Ok(false)` = written, uncertified.
		/// Approved gateway for this signing key, if any.
		pub fn approved_gateway_of(attester: &T::AccountId) -> Option<u32> {
			let id = GatewayOfKey::<T>::get(attester)?;
			let gateway = KycGateways::<T>::get(id)?;
			if gateway.approved && gateway.key == *attester {
				Some(id)
			} else {
				None
			}
		}

		pub fn gateway(id: u32) -> Option<KycGateway<T::AccountId, T::MaxGatewayNameLen>> {
			KycGateways::<T>::get(id)
		}

		pub fn person_sign_cert(
			attester: &T::AccountId,
		) -> Option<AppPersonSignCert<T::MaxAppVersionLen>> {
			AppPersonSignCerts::<T>::get(attester)
		}

		fn attester_certified(attester: &T::AccountId) -> Result<bool, Error<T>> {
			if T::IsIdentityAttester::contains(attester) || Self::approved_gateway_of(attester).is_some()
			{
				return Ok(true);
			}
			let app_id = AppOfAttester::<T>::get(attester).ok_or(Error::<T>::NotAttester)?;
			let app = Apps::<T>::get(app_id).ok_or(Error::<T>::UnknownApp)?;
			ensure!(app.status != AppStatus::Suspended, Error::<T>::AppSuspended);
			Ok(app.status == AppStatus::Approved && app.identity_attester_approved)
		}

		fn attester_may_revoke(attester: &T::AccountId) -> bool {
			T::IsIdentityAttester::contains(attester)
				|| Self::approved_gateway_of(attester).is_some()
				|| AppOfAttester::<T>::contains_key(attester)
		}

		fn live_certified(record: &KycRecord<T::AccountId>) -> bool {
			if !record.certified_zooz {
				return false;
			}
			if T::IsIdentityAttester::contains(&record.attester)
				|| Self::approved_gateway_of(&record.attester).is_some()
			{
				return true;
			}
			let Some(app_id) = record.app_id.or_else(|| AppOfAttester::<T>::get(&record.attester))
			else {
				return false;
			};
			let Some(app) = Apps::<T>::get(app_id) else {
				return false;
			};
			app.status == AppStatus::Approved
				&& app.identity_attester_approved
				&& app.attester.as_ref() == Some(&record.attester)
		}

		fn may_revoke_record(attester: &T::AccountId, record: &KycRecord<T::AccountId>) -> bool {
			if record.attester == *attester {
				return true;
			}
			if record.app_id.is_none()
				&& T::IsIdentityAttester::contains(attester)
				&& !T::IsIdentityAttester::contains(&record.attester)
			{
				return true;
			}
			match (record.app_id, AppOfAttester::<T>::get(attester)) {
				(Some(written), Some(current)) => written == current,
				_ => false,
			}
		}

		/// Suspended app, or app row already gone after `close_app`.
		fn record_inactive(record: &KycRecord<T::AccountId>) -> bool {
			let Some(app_id) = record.app_id.or_else(|| AppOfAttester::<T>::get(&record.attester))
			else {
				return false;
			};
			match Apps::<T>::get(app_id) {
				None => true,
				Some(app) => app.status == AppStatus::Suspended,
			}
		}

		fn occupies_slot(record: &KycRecord<T::AccountId>) -> bool {
			!Self::record_inactive(record)
		}

		fn same_issuer(
			record: &KycRecord<T::AccountId>,
			attester: &T::AccountId,
			app_id: Option<u32>,
		) -> bool {
			match (record.app_id, app_id) {
				(Some(stored), Some(current)) => stored == current,
				(None, None) => record.attester == *attester,
				_ => false,
			}
		}

		fn drop_suspended_records(kyc_address: &T::AccountId) {
			KycAttestations::<T>::mutate(kyc_address, |list| {
				list.retain(|record| !Self::record_inactive(record));
			});
			if KycAttestations::<T>::get(kyc_address).is_empty() {
				KycAttestations::<T>::remove(kyc_address);
			}
		}

		fn drop_same_issuer(
			kyc_address: &T::AccountId,
			attester: &T::AccountId,
			app_id: Option<u32>,
		) {
			KycAttestations::<T>::mutate(kyc_address, |list| {
				list.retain(|record| !Self::same_issuer(record, attester, app_id));
			});
			if KycAttestations::<T>::get(kyc_address).is_empty() {
				KycAttestations::<T>::remove(kyc_address);
			}
		}

		fn find_record(
			kyc_address: &T::AccountId,
			attestation_id: u32,
		) -> Result<KycRecord<T::AccountId>, Error<T>> {
			KycAttestations::<T>::get(kyc_address)
				.into_iter()
				.find(|r| r.attestation_id == attestation_id)
				.ok_or(Error::<T>::UnknownKyc)
		}

		fn remove_attestation(kyc_address: &T::AccountId, attestation_id: u32) {
			KycAttestations::<T>::mutate(kyc_address, |list| {
				list.retain(|r| r.attestation_id != attestation_id);
			});
			if KycAttestations::<T>::get(kyc_address).is_empty() {
				KycAttestations::<T>::remove(kyc_address);
			}
		}

		fn release_deposit(
			app_id: u32,
			app: &AppInfo<T::AccountId, T::MaxCompanyLen, BalanceOf<T>>,
		) -> DispatchResult {
			T::Currency::release(
				&T::RuntimeHoldReason::from(HoldReason::AppRegistration),
				&app.owner,
				app.deposit,
				Precision::Exact,
			)
			.map_err(|_| Error::<T>::InsufficientDeposit)?;
			Apps::<T>::mutate(app_id, |maybe| {
				if let Some(stored) = maybe {
					stored.deposit_held = false;
				}
			});
			Self::deposit_event(Event::AppDepositRefunded {
				app_id,
				owner: app.owner.clone(),
			});
			Ok(())
		}
	}
}
