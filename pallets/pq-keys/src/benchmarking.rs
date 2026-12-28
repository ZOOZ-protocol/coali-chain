//! Benchmarks for `pallet-pq-keys`.

use super::*;
use crate::Pallet as PqKeysPallet;
use frame_benchmarking::v2::*;
use frame_system::RawOrigin;
use sp_core::{sr25519, Pair};

const SEED: u32 = 0;

/// Deterministic RNG for ML-DSA keygen/sign inside WASM benchmarks (no `getrandom`).
struct BenchRng {
	seed: [u8; 32],
	ctr: u64,
}

impl BenchRng {
	fn new(seed: [u8; 32]) -> Self {
		Self { seed, ctr: 0 }
	}
}

impl rand_core::RngCore for BenchRng {
	fn next_u32(&mut self) -> u32 {
		let mut b = [0u8; 4];
		self.fill_bytes(&mut b);
		u32::from_le_bytes(b)
	}
	fn next_u64(&mut self) -> u64 {
		let mut b = [0u8; 8];
		self.fill_bytes(&mut b);
		u64::from_le_bytes(b)
	}
	fn fill_bytes(&mut self, dest: &mut [u8]) {
		for b in dest.iter_mut() {
			let i = (self.ctr as usize) % 32;
			*b = self.seed[i] ^ (self.ctr as u8).wrapping_mul(31);
			self.ctr = self.ctr.wrapping_add(1);
		}
	}
	fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand_core::Error> {
		self.fill_bytes(dest);
		Ok(())
	}
}

impl rand_core::CryptoRng for BenchRng {}

fn account<T: Config>(i: u32) -> T::AccountId
where
	T::AccountId: From<[u8; 32]>,
{
	let mut seed = [0u8; 32];
	seed[0..4].copy_from_slice(&i.to_le_bytes());
	seed[4..8].copy_from_slice(&SEED.to_le_bytes());
	let pair = sr25519::Pair::from_seed(&seed);
	T::AccountId::from(pair.public().0)
}

#[benchmarks(where T::AccountId: From<[u8; 32]>)]
mod benchmarks {
	use super::*;
	use fips204::traits::{KeyGen, SerDes, Signer as MlDsaSigner};

	#[benchmark]
	fn register_pq_key() {
		let who = account::<T>(1);
		let mut rng = BenchRng::new([7u8; 32]);
		let (pk, sk) = fips204::ml_dsa_65::KG::try_keygen_with_rng(&mut rng).expect("keygen");
		let pk_bytes = pk.into_bytes();
		let payload = register_payload(&T::ChainTag::get(), &who, &pk_bytes);
		let sig = sk.try_sign_with_rng(&mut rng, &payload, &[]).expect("sign");
		let mldsa_pk: MlDsa65Public = pk_bytes.to_vec().try_into().expect("pk");
		let mldsa_sig: MlDsa65Signature = sig.to_vec().try_into().expect("sig");

		#[extrinsic_call]
		_(RawOrigin::Signed(who.clone()), mldsa_pk, mldsa_sig, None);

		assert!(AccountPqKeys::<T>::contains_key(&who));
	}

	#[benchmark]
	fn force_reset_pq_key() {
		let who = account::<T>(2);
		let mut rng = BenchRng::new([9u8; 32]);
		let (pk, sk) = fips204::ml_dsa_65::KG::try_keygen_with_rng(&mut rng).expect("keygen");
		let pk_bytes = pk.into_bytes();
		let payload = register_payload(&T::ChainTag::get(), &who, &pk_bytes);
		let sig = sk.try_sign_with_rng(&mut rng, &payload, &[]).expect("sign");
		assert_ok!(PqKeysPallet::<T>::register_pq_key(
			RawOrigin::Signed(who.clone()).into(),
			pk_bytes.to_vec().try_into().expect("pk"),
			sig.to_vec().try_into().expect("sig"),
			None,
		));

		#[extrinsic_call]
		_(RawOrigin::Root, who.clone());

		assert!(!AccountPqKeys::<T>::contains_key(&who));
	}

	#[benchmark]
	fn set_attester_pq_required() {
		#[extrinsic_call]
		_(RawOrigin::Root, true);

		assert!(AttesterPqRequired::<T>::get());
	}

	impl_benchmark_test_suite!(PqKeysPallet, crate::mock::new_test_ext(), crate::mock::Test);
}

use frame_support::assert_ok;
