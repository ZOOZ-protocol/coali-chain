//! Weight functions for `pallet_pq_keys`.
//!
//! Extension verify cost aligned with hybrid `record_vote` ML-DSA verify (~276 µs
//! wasmtime on M-series). Runtime charges `Margin<_, 3>` until re-run on reference HW.

#![cfg_attr(rustfmt, rustfmt_skip)]
#![allow(unused_parens)]
#![allow(unused_imports)]
#![allow(missing_docs)]

use core::marker::PhantomData;
use frame_support::{
	traits::Get,
	weights::{constants::RocksDbWeight, Weight},
};

pub trait WeightInfo {
	fn register_pq_key() -> Weight;
	fn force_reset_pq_key() -> Weight;
	fn set_attester_pq_required() -> Weight;
	fn check_pq_none() -> Weight;
	fn check_pq_verify() -> Weight;
}

pub struct SubstrateWeight<T>(PhantomData<T>);
impl<T: frame_system::Config> WeightInfo for SubstrateWeight<T> {
	fn register_pq_key() -> Weight {
		// Two ML-DSA verifies in worst case (rotate); storage r/w of one key.
		Weight::from_parts(550_000_000, 3_000)
			.saturating_add(T::DbWeight::get().reads(1_u64))
			.saturating_add(T::DbWeight::get().writes(1_u64))
	}
	fn force_reset_pq_key() -> Weight {
		Weight::from_parts(20_000_000, 3_000)
			.saturating_add(T::DbWeight::get().reads(1_u64))
			.saturating_add(T::DbWeight::get().writes(1_u64))
	}
	fn set_attester_pq_required() -> Weight {
		Weight::from_parts(15_000_000, 1_500)
			.saturating_add(T::DbWeight::get().reads(0_u64))
			.saturating_add(T::DbWeight::get().writes(1_u64))
	}
	fn check_pq_none() -> Weight {
		Weight::from_parts(10_000_000, 3_000)
			.saturating_add(T::DbWeight::get().reads(2_u64))
	}
	fn check_pq_verify() -> Weight {
		// ML-DSA-65 verify + key lookup; aligned with hybrid vote verify path.
		Weight::from_parts(280_000_000, 3_500)
			.saturating_add(T::DbWeight::get().reads(2_u64))
	}
}

impl WeightInfo for () {
	fn register_pq_key() -> Weight {
		Weight::from_parts(550_000_000, 3_000)
			.saturating_add(RocksDbWeight::get().reads(1_u64))
			.saturating_add(RocksDbWeight::get().writes(1_u64))
	}
	fn force_reset_pq_key() -> Weight {
		Weight::from_parts(20_000_000, 3_000)
			.saturating_add(RocksDbWeight::get().reads(1_u64))
			.saturating_add(RocksDbWeight::get().writes(1_u64))
	}
	fn set_attester_pq_required() -> Weight {
		Weight::from_parts(15_000_000, 1_500)
			.saturating_add(RocksDbWeight::get().writes(1_u64))
	}
	fn check_pq_none() -> Weight {
		Weight::from_parts(10_000_000, 3_000)
			.saturating_add(RocksDbWeight::get().reads(2_u64))
	}
	fn check_pq_verify() -> Weight {
		Weight::from_parts(280_000_000, 3_500)
			.saturating_add(RocksDbWeight::get().reads(2_u64))
	}
}

/// `W` with execution time × `N` (dev machine vs validator). DB/proof kept as measured.
pub struct Margin<W, const N: u64>(PhantomData<W>);

impl<W: WeightInfo, const N: u64> WeightInfo for Margin<W, N> {
	fn register_pq_key() -> Weight {
		let w = W::register_pq_key();
		Weight::from_parts(w.ref_time().saturating_mul(N), w.proof_size())
	}
	fn force_reset_pq_key() -> Weight {
		let w = W::force_reset_pq_key();
		Weight::from_parts(w.ref_time().saturating_mul(N), w.proof_size())
	}
	fn set_attester_pq_required() -> Weight {
		let w = W::set_attester_pq_required();
		Weight::from_parts(w.ref_time().saturating_mul(N), w.proof_size())
	}
	fn check_pq_none() -> Weight {
		let w = W::check_pq_none();
		Weight::from_parts(w.ref_time().saturating_mul(N), w.proof_size())
	}
	fn check_pq_verify() -> Weight {
		let w = W::check_pq_verify();
		Weight::from_parts(w.ref_time().saturating_mul(N), w.proof_size())
	}
}
