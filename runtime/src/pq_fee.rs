//! Which extrinsic bytes are post-quantum material.
//!
//! Only these pay [`pallet_zooz_economy::PQ_LENGTH_DIVISOR`]. Everything else, including a
//! `system.remark` of any size, pays the full per-byte rate.

use codec::Encode;
use sp_runtime::generic::Preamble;

use crate::{Runtime, RuntimeCall, UncheckedExtrinsic};

/// Encoded `mldsa_pk` / `mldsa_sig` bytes inside `call`, including batches and wrappers.
pub fn call_pq_bytes(call: &RuntimeCall) -> u32 {
	match call {
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote { voter_signature, .. }) => {
			proof_bytes(voter_signature)
		},
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust { truster_signature, .. }) => {
			proof_bytes(truster_signature)
		},
		RuntimeCall::PqKeys(pallet_pq_keys::Call::register_pq_key { mldsa_pk, mldsa_sig, old_mldsa_sig }) => {
			let mut n = mldsa_pk.encoded_size().saturating_add(mldsa_sig.encoded_size());
			if let Some(old) = old_mldsa_sig {
				n = n.saturating_add(old.encoded_size());
			}
			n as u32
		},
		RuntimeCall::Utility(pallet_utility::Call::batch { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::force_batch { calls }) => sum_calls(calls),
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, .. }) => call_pq_bytes(call),
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			call_pq_bytes(main).saturating_add(call_pq_bytes(fallback))
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { call, .. }) |
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced { call, .. }) => call_pq_bytes(call),
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { call, .. }) |
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { call, .. }) => call_pq_bytes(call),
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { call }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { call, .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { call, .. }) => call_pq_bytes(call),
		_ => 0,
	}
}

fn proof_bytes<S>(proof: &pallet_coali_ledger::UserProof<S>) -> u32 {
	match proof {
		pallet_coali_ledger::UserProof::Hybrid { mldsa_pk, mldsa_sig, .. } => {
			mldsa_pk.encoded_size().saturating_add(mldsa_sig.encoded_size()) as u32
		},
		pallet_coali_ledger::UserProof::Classic(_) => 0,
	}
}

fn sum_calls(calls: &[RuntimeCall]) -> u32 {
	calls.iter().fold(0u32, |acc, call| acc.saturating_add(call_pq_bytes(call)))
}

fn extension_bytes(ext: &crate::TxExtension) -> u32 {
	pallet_pq_keys::pq_signature_bytes(&ext.4.mldsa_sig)
}

/// Post-quantum bytes in a full extrinsic: the call's proofs plus `CheckPqSignature`.
pub fn extrinsic_pq_bytes(xt: &UncheckedExtrinsic) -> u32 {
	let from_ext = match &xt.preamble {
		Preamble::Signed(_, _, ext) => extension_bytes(ext),
		// Relayer transactions are signed (extrinsic version 4). A general extrinsic
		// pays the full rate on its extension bytes.
		_ => 0,
	};
	call_pq_bytes(&xt.function).saturating_add(from_ext)
}

/// `full_fee` is [`pallet_transaction_payment::Pallet::compute_fee`] (every byte at the full
/// rate). Returns what the signer actually pays.
pub fn fee_after_pq_discount(full_fee: u128, len: u32, pq_bytes: u32, pays: frame_support::dispatch::Pays) -> u128 {
	use frame_support::dispatch::Pays;
	if pays == Pays::No {
		return full_fee;
	}
	full_fee.saturating_sub(pallet_zooz_economy::Pallet::<Runtime>::pq_length_discount(len, pq_bytes))
}
