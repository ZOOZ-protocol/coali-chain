//! Weight functions for `pallet_pq_keys`.
//!
//! Extension verify cost aligned with hybrid `record_vote` ML-DSA verify (~276 µs
//! wasmtime on M-series). Runtime charges `Margin<_, 3>` on the compute part only
//! until re-run on reference HW. RocksDb reads and writes are not multiplied.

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

fn scale_cpu<const N: u64>(w: Weight, reads: u64, writes: u64) -> Weight {
	let db = RocksDbWeight::get().reads(reads).saturating_add(RocksDbWeight::get().writes(writes));
	let cpu = w.ref_time().saturating_sub(db.ref_time());
	Weight::from_parts(cpu.saturating_mul(N).saturating_add(db.ref_time()), w.proof_size())
}

impl<W: WeightInfo, const N: u64> WeightInfo for Margin<W, N> {
	fn register_pq_key() -> Weight {
		scale_cpu::<N>(W::register_pq_key(), 1, 1)
	}
	fn force_reset_pq_key() -> Weight {
		scale_cpu::<N>(W::force_reset_pq_key(), 1, 1)
	}
	fn set_attester_pq_required() -> Weight {
		scale_cpu::<N>(W::set_attester_pq_required(), 0, 1)
	}
	fn check_pq_none() -> Weight {
		scale_cpu::<N>(W::check_pq_none(), 2, 0)
	}
	fn check_pq_verify() -> Weight {
		scale_cpu::<N>(W::check_pq_verify(), 2, 0)
	}
}
