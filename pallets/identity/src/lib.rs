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

use codec::{Decode, DecodeWithMemTracking, Encode, MaxEncodedLen};
use frame_support::pallet_prelude::*;
use scale_info::TypeInfo;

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
pub struct AppInfo<AccountId, MaxCompanyLen: Get<u32>> {
	pub owner: AccountId,
	pub company: BoundedVec<u8, MaxCompanyLen>,
	pub status: AppStatus,
	pub kyb: KybStatus,
	pub identity_attester_approved: bool,
	pub attester: Option<AccountId>,
	/// True while the `register_app` deposit is still reserved on the owner.
	pub deposit_held: bool,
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
	pub certified_zooz: bool,
}

#[frame_support::pallet]
pub mod pallet {
	use super::*;
	use frame_support::traits::{
		fungible::{Inspect, MutateHold},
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
		#[pallet::constant]
		type MaxCompanyLen: Get<u32>;
		#[pallet::constant]
		type MaxAttestationsPerAddress: Get<u32>;
		/// Uncertified KYC cannot fill the whole list. Certified KYC may still write
		/// after this many uncertified records, up to `MaxAttestationsPerAddress`.
		#[pallet::constant]
		type MaxUncertifiedAttestationsPerAddress: Get<u32>;
		type Currency: Inspect<Self::AccountId>
			+ MutateHold<Self::AccountId, Reason = Self::RuntimeHoldReason>;
		type RuntimeHoldReason: From<HoldReason>;
		/// Deposit reserved by `register_app`. Separate from asset / NFT deposits.
		#[pallet::constant]
		type AppDeposit: Get<<Self::Currency as Inspect<Self::AccountId>>::Balance>;
	}

	#[pallet::composite_enum]
	pub enum HoldReason {
		/// Deposit held while an uncertified app is registered.
		AppRegistration,
	}

	#[pallet::storage]
	pub type NextAppId<T: Config> = StorageValue<_, u32, ValueQuery>;

	#[pallet::storage]
	pub type Apps<T: Config> = StorageMap<
		_,
		Blake2_128Concat,
		u32,
		AppInfo<T::AccountId, T::MaxCompanyLen>,
		OptionQuery,
	>;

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

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		AppRegistered { app_id: u32, owner: T::AccountId },
		AppAttesterSet { app_id: u32, attester: T::AccountId },
		AppStatusSet { app_id: u32, status: AppStatus },
		AppKybSet { app_id: u32, kyb: KybStatus },
		AppIdentityAttesterApprovalSet { app_id: u32, approved: bool },
		AppClosed { app_id: u32, owner: T::AccountId },
		AppDepositRefunded { app_id: u32, owner: T::AccountId },
		AppDepositKept { app_id: u32, owner: T::AccountId },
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
	}

	const BASE: u64 = 20_000_000;

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		#[pallet::call_index(0)]
		#[pallet::weight(Weight::from_parts(BASE, 2_000).saturating_add(T::DbWeight::get().writes(2)))]
		pub fn register_app(
			origin: OriginFor<T>,
			company: BoundedVec<u8, T::MaxCompanyLen>,
		) -> DispatchResult {
			let owner = ensure_signed(origin)?;
			T::Currency::hold(
				&T::RuntimeHoldReason::from(HoldReason::AppRegistration),
				&owner,
				T::AppDeposit::get(),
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
				},
			);
			Self::deposit_event(Event::AppRegistered { app_id, owner });
			Ok(())
		}

		#[pallet::call_index(1)]
		#[pallet::weight(Weight::from_parts(BASE, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 2)))]
		pub fn set_app_attester(
			origin: OriginFor<T>,
			app_id: u32,
			attester: T::AccountId,
		) -> DispatchResult {
			let who = ensure_signed(origin)?;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				ensure!(app.owner == who, Error::<T>::NotAppOwner);
				ensure!(app.status != AppStatus::Suspended, Error::<T>::AppSuspended);
				if let Some(existing) = AppOfAttester::<T>::get(&attester) {
					ensure!(existing == app_id, Error::<T>::AttesterTaken);
				}
				if let Some(old) = app.attester.take() {
					AppOfAttester::<T>::remove(&old);
				}
				AppOfAttester::<T>::insert(&attester, app_id);
				app.attester = Some(attester.clone());
				Ok::<_, DispatchError>(())
			})?;
			Self::deposit_event(Event::AppAttesterSet { app_id, attester });
			Ok(())
		}

		#[pallet::call_index(2)]
		#[pallet::weight(Weight::from_parts(BASE, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
		pub fn set_app_status(origin: OriginFor<T>, app_id: u32, status: AppStatus) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			Apps::<T>::try_mutate(app_id, |maybe| {
				let app = maybe.as_mut().ok_or(Error::<T>::UnknownApp)?;
				app.status = status;
				Ok::<_, Error<T>>(())
			})?;
			Self::refund_if_certified(app_id)?;
			Self::deposit_event(Event::AppStatusSet { app_id, status });
			Ok(())
		}

		#[pallet::call_index(3)]
		#[pallet::weight(Weight::from_parts(BASE, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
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
		#[pallet::weight(Weight::from_parts(BASE, 1_000).saturating_add(T::DbWeight::get().reads_writes(1, 1)))]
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
			Self::refund_if_certified(app_id)?;
			Self::deposit_event(Event::AppIdentityAttesterApprovalSet { app_id, approved });
			Ok(())
		}

		/// Append one KYC attestation on `kyc_address`. Does not touch the real wallet
		/// and does not write `proofOfTrust.Verified`. The chain does not check duplicates.
		#[pallet::call_index(5)]
		#[pallet::weight(Weight::from_parts(BASE * 3, 4_000).saturating_add(T::DbWeight::get().reads_writes(4, 3)))]
		pub fn attest_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			level: u8,
			over_18: bool,
			expires_at: u64,
		) -> DispatchResult {
			let attester = ensure_signed(origin)?;
			ensure!((1..=3).contains(&level), Error::<T>::BadLevel);
			ensure!(expires_at > Self::now(), Error::<T>::BadExpiry);
			let certified_zooz = Self::attester_certified(&attester)?;
			let attestation_id = NextAttestationId::<T>::get(&kyc_address);
			KycAttestations::<T>::try_mutate(&kyc_address, |list| {
				if !certified_zooz {
					let uncertified =
						list.iter().filter(|record| !record.certified_zooz).count() as u32;
					ensure!(
						uncertified < T::MaxUncertifiedAttestationsPerAddress::get(),
						Error::<T>::TooManyUncertifiedAttestations
					);
				}
				list.try_push(KycRecord {
					attestation_id,
					level,
					over_18,
					attester: attester.clone(),
					attested_at: Self::now(),
					expires_at,
					certified_zooz,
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

		/// The attester who wrote the attestation may revoke it.
		#[pallet::call_index(6)]
		#[pallet::weight(Weight::from_parts(BASE * 2, 3_000).saturating_add(T::DbWeight::get().reads_writes(3, 2)))]
		pub fn revoke_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			attestation_id: u32,
		) -> DispatchResult {
			let attester = ensure_signed(origin)?;
			Self::attester_certified(&attester)?;
			let record = Self::find_record(&kyc_address, attestation_id)?;
			ensure!(record.attester == attester, Error::<T>::NotKycAttester);
			Self::remove_attestation(&kyc_address, attestation_id);
			Self::deposit_event(Event::KycRevoked { kyc_address, attestation_id, attester });
			Ok(())
		}

		#[pallet::call_index(7)]
		#[pallet::weight(Weight::from_parts(BASE * 2, 3_000).saturating_add(T::DbWeight::get().reads_writes(2, 2)))]
		pub fn force_revoke_kyc(
			origin: OriginFor<T>,
			kyc_address: T::AccountId,
			attestation_id: u32,
		) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			Self::find_record(&kyc_address, attestation_id)?;
			Self::remove_attestation(&kyc_address, attestation_id);
			Self::deposit_event(Event::KycRevoked {
				attester: kyc_address.clone(),
				kyc_address,
				attestation_id,
			});
			Ok(())
		}

		/// The KYC sub-address holder erases every attestation on that address.
		/// Votes and trusts already written stay; they are not linked back here.
		#[pallet::call_index(8)]
		#[pallet::weight(Weight::from_parts(BASE * 2, 3_000).saturating_add(T::DbWeight::get().reads_writes(1, 2)))]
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
		#[pallet::weight(Weight::from_parts(BASE, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 2)))]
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

		/// The owner closes the app. The registration deposit is returned unless the
		/// app is suspended: a suspension for abuse keeps the deposit.
		#[pallet::call_index(10)]
		#[pallet::weight(Weight::from_parts(BASE, 2_000).saturating_add(T::DbWeight::get().reads_writes(2, 3)))]
		pub fn close_app(origin: OriginFor<T>, app_id: u32) -> DispatchResult {
			let who = ensure_signed(origin)?;
			let app = Apps::<T>::get(app_id).ok_or(Error::<T>::UnknownApp)?;
			ensure!(app.owner == who, Error::<T>::NotAppOwner);
			if app.deposit_held {
				if app.status == AppStatus::Suspended {
					Self::deposit_event(Event::AppDepositKept {
						app_id,
						owner: app.owner.clone(),
					});
				} else {
					Self::release_deposit(app_id, &app)?;
				}
			}
			if let Some(attester) = app.attester {
				AppOfAttester::<T>::remove(&attester);
			}
			Apps::<T>::remove(app_id);
			Self::deposit_event(Event::AppClosed { app_id, owner: who });
			Ok(())
		}
	}

	impl<T: Config> Pallet<T> {
		pub fn now() -> u64 {
			T::Time::now().as_millis().min(u64::MAX as u128) as u64
		}

		pub fn active_attestations(
			kyc_address: &T::AccountId,
		) -> BoundedVec<KycRecord<T::AccountId>, T::MaxAttestationsPerAddress> {
			let now = Self::now();
			let mut active = BoundedVec::default();
			for record in KycAttestations::<T>::get(kyc_address) {
				if now < record.expires_at {
					let _ = active.try_push(record);
				}
			}
			active
		}

		/// `Ok(true)` = certified ZOOZ attester. `Ok(false)` = written, uncertified.
		fn attester_certified(attester: &T::AccountId) -> Result<bool, Error<T>> {
			if T::IsIdentityAttester::contains(attester) {
				return Ok(true);
			}
			let app_id = AppOfAttester::<T>::get(attester).ok_or(Error::<T>::NotAttester)?;
			let app = Apps::<T>::get(app_id).ok_or(Error::<T>::UnknownApp)?;
			ensure!(app.status != AppStatus::Suspended, Error::<T>::AppSuspended);
			Ok(app.status == AppStatus::Approved && app.identity_attester_approved)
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

		fn app_certified(app: &AppInfo<T::AccountId, T::MaxCompanyLen>) -> bool {
			app.status == AppStatus::Approved && app.identity_attester_approved
		}

		fn refund_if_certified(app_id: u32) -> DispatchResult {
			let Some(app) = Apps::<T>::get(app_id) else {
				return Ok(());
			};
			if app.deposit_held && Self::app_certified(&app) && app.status != AppStatus::Suspended {
				Self::release_deposit(app_id, &app)?;
			}
			Ok(())
		}

		fn release_deposit(
			app_id: u32,
			app: &AppInfo<T::AccountId, T::MaxCompanyLen>,
		) -> DispatchResult {
			T::Currency::release(
				&T::RuntimeHoldReason::from(HoldReason::AppRegistration),
				&app.owner,
				T::AppDeposit::get(),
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
