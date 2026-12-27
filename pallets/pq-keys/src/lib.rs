//! Durable ML-DSA-65 keys for Coali accounts (attesters first).
//!
//! # Deploy order
//!
//! See `docs/pq/DEPLOY-ORDER.md`: runtime → relayer that can sign ML-DSA → only
//! then `register_pq_key` for attesters.
//!
//! # Extension message
//!
//! `blake2_256(SCALE(ChainTag, inherited_implication))` where the implication
//! includes the call and following extension explicit/implicit data (genesis,
//! era, nonce, … when `CheckPqSignature` sits before `CheckGenesis` in the
//! runtime `TxExtension` tuple).

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub use pallet::*;
pub use weights::WeightInfo;

#[cfg(feature = "runtime-benchmarks")]
mod benchmarking;
#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;
pub mod weights;

use alloc::vec::Vec;
use codec::{Decode, DecodeWithMemTracking, Encode};
use frame_support::{pallet_prelude::Weight, traits::Get};
use scale_info::TypeInfo;
use sp_runtime::{
	impl_tx_ext_default,
	traits::{
		DispatchInfoOf, Dispatchable, Hash as HashT, Implication, TransactionExtension,
	},
	transaction_validity::{
		InvalidTransaction, TransactionSource, TransactionValidityError, ValidTransaction,
	},
};

/// Register / rotate payload context.
pub const REGISTER_CONTEXT: &[u8] = b"coali/pq-register/v1";

/// Maximum nesting walked when looking for a proxy inside a batch or wrapper.
pub const MAX_PROXY_WALK_DEPTH: u32 = 8;

/// Extracts the `real` accounts of proxy calls, including when nested.
pub trait CallProxyReal<Call, AccountId> {
	fn proxy_real(_call: &Call) -> Option<AccountId> {
		None
	}
	/// Every `real` reached by a proxy in `call`. Empty when there is no proxy.
	fn proxy_reals(call: &Call) -> alloc::vec::Vec<AccountId> {
		Self::proxy_real(call).into_iter().collect()
	}
	/// True when wrappers nest deeper than [`MAX_PROXY_WALK_DEPTH`].
	fn proxy_walk_too_deep(_call: &Call) -> bool {
		false
	}
}

impl<Call, AccountId> CallProxyReal<Call, AccountId> for () {}

/// ML-DSA-65 (FIPS 204) public key size.
pub const ML_DSA_65_PK_LEN: usize = fips204::ml_dsa_65::PK_LEN;
/// ML-DSA-65 (FIPS 204) signature size.
pub const ML_DSA_65_SIG_LEN: usize = fips204::ml_dsa_65::SIG_LEN;

/// Heap-backed so SCALE metadata stays manageable.
pub type MlDsa65Public =
	frame_support::BoundedVec<u8, frame_support::traits::ConstU32<{ ML_DSA_65_PK_LEN as u32 }>>;
/// ML-DSA-65 signature bytes.
pub type MlDsa65Signature =
	frame_support::BoundedVec<u8, frame_support::traits::ConstU32<{ ML_DSA_65_SIG_LEN as u32 }>>;

/// Encoded size of a `CheckPqSignature` ML-DSA signature, or 0 when the extension carries none.
/// `ChargeTransactionPayment` reads [`extension_pq_bytes`], which [`CheckPqSignature::validate`]
/// sets from this before it runs (the extension sits earlier in the tuple).
pub fn pq_signature_bytes(sig: &Option<MlDsa65Signature>) -> u32 {
	sig.as_ref().map(|s| s.encoded_size() as u32).unwrap_or(0)
}

#[cfg(feature = "std")]
std::thread_local! {
	static EXTENSION_PQ_BYTES: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

#[cfg(not(feature = "std"))]
static EXTENSION_PQ_BYTES: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);

/// Bytes of the `CheckPqSignature` currently being validated. Zero until that extension's
/// `validate` runs, which is before the fee extension.
pub fn extension_pq_bytes() -> u32 {
	#[cfg(feature = "std")]
	{
		EXTENSION_PQ_BYTES.with(|c| c.get())
	}
	#[cfg(not(feature = "std"))]
	{
		EXTENSION_PQ_BYTES.load(core::sync::atomic::Ordering::Relaxed)
	}
}

pub(crate) fn set_extension_pq_bytes(n: u32) {
	#[cfg(feature = "std")]
	EXTENSION_PQ_BYTES.with(|c| c.set(n));
	#[cfg(not(feature = "std"))]
	EXTENSION_PQ_BYTES.store(n, core::sync::atomic::Ordering::Relaxed);
}

/// Verify an ML-DSA-65 signature over `message` (empty NIST context).
pub fn verify_ml_dsa_65(
	pk_bytes: &[u8; ML_DSA_65_PK_LEN],
	sig: &[u8; ML_DSA_65_SIG_LEN],
	message: &[u8],
) -> bool {
	use fips204::traits::{SerDes, Verifier};
	let Ok(pk) = fips204::ml_dsa_65::PublicKey::try_from_bytes(*pk_bytes) else {
		return false;
	};
	pk.verify(message, sig, &[])
}

/// Bytes the new ML-DSA key signs on `register_pq_key` (and the old key on rotate).
pub fn register_payload(chain_tag: &[u8; 8], who: impl Encode, pk: &[u8; ML_DSA_65_PK_LEN]) -> Vec<u8> {
	(REGISTER_CONTEXT, chain_tag, who, sp_runtime::traits::BlakeTwo256::hash(pk)).encode()
}

/// Message hashed for the transaction extension: `blake2_256(SCALE(ChainTag ‖ implication))`.
pub fn extension_message(chain_tag: &[u8; 8], implication: &impl Encode) -> [u8; 32] {
	sp_runtime::traits::BlakeTwo256::hash(&(chain_tag, implication).encode()).into()
}

fn pk_array(pk: &MlDsa65Public) -> Option<[u8; ML_DSA_65_PK_LEN]> {
	pk.as_slice().try_into().ok()
}

fn sig_array(sig: &MlDsa65Signature) -> Option<[u8; ML_DSA_65_SIG_LEN]> {
	sig.as_slice().try_into().ok()
}

#[frame_support::pallet]
pub mod pallet {
	use super::*;
	use frame_support::{pallet_prelude::*, traits::Contains};
	use frame_system::pallet_prelude::*;

	#[pallet::pallet]
	pub struct Pallet<T>(_);

	#[pallet::config]
	pub trait Config: frame_system::Config {
		/// Domain separator mixed into register + extension messages; must differ per network.
		#[pallet::constant]
		type ChainTag: Get<[u8; 8]>;
		/// Root (or governance) for force-reset and mandatory flag.
		type AdminOrigin: EnsureOrigin<Self::RuntimeOrigin>;
		/// Ledger attesters (apps).
		type IsLedgerAttester: frame_support::traits::Contains<Self::AccountId>;
		/// Identity attesters (incl. KYC-3 when that account is an identity attester).
		type IsIdentityAttester: frame_support::traits::Contains<Self::AccountId>;
		/// If the call is `proxy` / `proxy_announced`, the `real` account.
		type CallProxyReal: CallProxyReal<Self::RuntimeCall, Self::AccountId>;
		type WeightInfo: WeightInfo;
	}

	/// Registered ML-DSA-65 public key per account.
	#[pallet::storage]
	pub type AccountPqKeys<T: Config> =
		StorageMap<_, Blake2_128Concat, T::AccountId, MlDsa65Public, OptionQuery>;

	/// When true, every ledger or identity attester must have a registered PQ key.
	#[pallet::storage]
	pub type AttesterPqRequired<T: Config> = StorageValue<_, bool, ValueQuery>;

	#[pallet::event]
	#[pallet::generate_deposit(pub(super) fn deposit_event)]
	pub enum Event<T: Config> {
		PqKeyRegistered { who: T::AccountId, pk_hash: T::Hash },
		PqKeyRotated { who: T::AccountId, pk_hash: T::Hash },
		PqKeyForceReset { who: T::AccountId },
		AttesterPqRequiredSet { required: bool },
	}

	#[pallet::error]
	pub enum Error<T> {
		BadMlDsaPublic,
		BadMlDsaSignature,
		OldKeySignatureRequired,
		BadOldKeySignature,
		NoPqKey,
	}

	#[pallet::call]
	impl<T: Config> Pallet<T> {
		/// Register or rotate the caller's ML-DSA-65 key.
		///
		/// First registration: `mldsa_sig` from the new key over [`register_payload`].
		/// Rotation: same, plus `old_mldsa_sig` from the currently registered key.
		/// There is no unregister; use [`Self::force_reset_pq_key`] (root) if the key is lost.
		#[pallet::call_index(0)]
		#[pallet::weight(T::WeightInfo::register_pq_key())]
		pub fn register_pq_key(
			origin: OriginFor<T>,
			mldsa_pk: MlDsa65Public,
			mldsa_sig: MlDsa65Signature,
			old_mldsa_sig: Option<MlDsa65Signature>,
		) -> DispatchResult {
			let who = ensure_signed(origin)?;
			let pk = pk_array(&mldsa_pk).ok_or(Error::<T>::BadMlDsaPublic)?;
			let sig = sig_array(&mldsa_sig).ok_or(Error::<T>::BadMlDsaSignature)?;
			let payload = register_payload(&T::ChainTag::get(), &who, &pk);
			ensure!(verify_ml_dsa_65(&pk, &sig, &payload), Error::<T>::BadMlDsaSignature);

			if let Some(old_pk_vec) = AccountPqKeys::<T>::get(&who) {
				let old_pk = pk_array(&old_pk_vec).ok_or(Error::<T>::BadMlDsaPublic)?;
				let old_sig_bv = old_mldsa_sig.ok_or(Error::<T>::OldKeySignatureRequired)?;
				let old_sig = sig_array(&old_sig_bv).ok_or(Error::<T>::BadOldKeySignature)?;
				ensure!(
					verify_ml_dsa_65(&old_pk, &old_sig, &payload),
					Error::<T>::BadOldKeySignature
				);
				AccountPqKeys::<T>::insert(&who, mldsa_pk);
				Self::deposit_event(Event::PqKeyRotated {
					who,
					pk_hash: T::Hashing::hash(&pk),
				});
			} else {
				ensure!(old_mldsa_sig.is_none(), Error::<T>::BadOldKeySignature);
				AccountPqKeys::<T>::insert(&who, mldsa_pk);
				Self::deposit_event(Event::PqKeyRegistered {
					who,
					pk_hash: T::Hashing::hash(&pk),
				});
			}
			Ok(())
		}

		/// Root-only: wipe a registered PQ key (lost-key recovery). Emits [`Event::PqKeyForceReset`].
		#[pallet::call_index(1)]
		#[pallet::weight(T::WeightInfo::force_reset_pq_key())]
		pub fn force_reset_pq_key(origin: OriginFor<T>, who: T::AccountId) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			ensure!(AccountPqKeys::<T>::contains_key(&who), Error::<T>::NoPqKey);
			AccountPqKeys::<T>::remove(&who);
			Self::deposit_event(Event::PqKeyForceReset { who });
			Ok(())
		}

		/// Root-only: when true, ledger + identity attesters must have a PQ key registered.
		#[pallet::call_index(2)]
		#[pallet::weight(T::WeightInfo::set_attester_pq_required())]
		pub fn set_attester_pq_required(origin: OriginFor<T>, required: bool) -> DispatchResult {
			T::AdminOrigin::ensure_origin(origin)?;
			AttesterPqRequired::<T>::put(required);
			Self::deposit_event(Event::AttesterPqRequiredSet { required });
			Ok(())
		}
	}

	impl<T: Config> Pallet<T> {
		pub fn has_pq_key(who: &T::AccountId) -> bool {
			AccountPqKeys::<T>::contains_key(who)
		}

		pub(crate) fn is_attester(who: &T::AccountId) -> bool {
			T::IsLedgerAttester::contains(who) || T::IsIdentityAttester::contains(who)
		}
	}
}

/// Transaction extension: if the signer has a registered PQ key, require a valid ML-DSA-65
/// signature over [`extension_message`]. Place **before** `CheckGenesis` in the runtime tuple so
/// genesis (and later implicits) sit in `inherited_implication`.
#[derive(Encode, Decode, DecodeWithMemTracking, Clone, Eq, PartialEq, TypeInfo)]
#[scale_info(skip_type_params(T))]
pub struct CheckPqSignature<T: Config + Send + Sync> {
	pub mldsa_sig: Option<MlDsa65Signature>,
	#[codec(skip)]
	_phantom: core::marker::PhantomData<T>,
}

impl<T: Config + Send + Sync> CheckPqSignature<T> {
	pub fn new() -> Self {
		Self { mldsa_sig: None, _phantom: core::marker::PhantomData }
	}

	pub fn from_signature(sig: MlDsa65Signature) -> Self {
		Self { mldsa_sig: Some(sig), _phantom: core::marker::PhantomData }
	}
}

impl<T: Config + Send + Sync> Default for CheckPqSignature<T> {
	fn default() -> Self {
		Self::new()
	}
}

impl<T: Config + Send + Sync> core::fmt::Debug for CheckPqSignature<T> {
	#[cfg(feature = "std")]
	fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
		write!(f, "CheckPqSignature({:?})", self.mldsa_sig.as_ref().map(|s| s.len()))
	}
	#[cfg(not(feature = "std"))]
	fn fmt(&self, _: &mut core::fmt::Formatter) -> core::fmt::Result {
		Ok(())
	}
}

impl<T: Config + Send + Sync> TransactionExtension<T::RuntimeCall> for CheckPqSignature<T>
where
	T::RuntimeCall: Dispatchable,
{
	const IDENTIFIER: &'static str = "CheckPqSignature";
	type Implicit = ();
	type Val = ();
	type Pre = ();

	fn weight(&self, _: &T::RuntimeCall) -> Weight {
		match self.mldsa_sig {
			None => T::WeightInfo::check_pq_none(),
			Some(_) => T::WeightInfo::check_pq_verify(),
		}
	}

	fn validate(
		&self,
		origin: <T::RuntimeCall as Dispatchable>::RuntimeOrigin,
		call: &T::RuntimeCall,
		_info: &DispatchInfoOf<T::RuntimeCall>,
		_len: usize,
		_self_implicit: Self::Implicit,
		inherited_implication: &impl Implication,
		_source: TransactionSource,
	) -> Result<
		(ValidTransaction, Self::Val, <T::RuntimeCall as Dispatchable>::RuntimeOrigin),
		TransactionValidityError,
	> {
		// Counted even when this extension then accepts without verifying: the bytes are in
		// the extrinsic either way. Must run before every return so a previous extrinsic
		// cannot leak its size into this one.
		set_extension_pq_bytes(pq_signature_bytes(&self.mldsa_sig));

		let Ok(who) = frame_system::ensure_signed(origin.clone()) else {
			return Ok((ValidTransaction::default(), (), origin));
		};

		if T::CallProxyReal::proxy_walk_too_deep(call) {
			return Err(InvalidTransaction::BadProof.into());
		}
		for real in T::CallProxyReal::proxy_reals(call) {
			if Pallet::<T>::has_pq_key(&real) ||
				(AttesterPqRequired::<T>::get() && Pallet::<T>::is_attester(&real))
			{
				return Err(InvalidTransaction::BadProof.into());
			}
		}

		if AttesterPqRequired::<T>::get() &&
			Pallet::<T>::is_attester(&who) &&
			!Pallet::<T>::has_pq_key(&who)
		{
			return Err(InvalidTransaction::Custom(1).into());
		}

		let Some(pk_bv) = AccountPqKeys::<T>::get(&who) else {
			return Ok((ValidTransaction::default(), (), origin));
		};

		let Some(sig_bv) = self.mldsa_sig.as_ref() else {
			return Err(InvalidTransaction::BadProof.into());
		};
		let pk = pk_array(&pk_bv).ok_or(InvalidTransaction::BadProof)?;
		let sig = sig_array(sig_bv).ok_or(InvalidTransaction::BadProof)?;
		let msg = extension_message(&T::ChainTag::get(), inherited_implication);
		if !verify_ml_dsa_65(&pk, &sig, &msg) {
			return Err(InvalidTransaction::BadProof.into());
		}
		Ok((ValidTransaction::default(), (), origin))
	}

	impl_tx_ext_default!(T::RuntimeCall; prepare);
}
