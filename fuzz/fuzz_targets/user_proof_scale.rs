//! Fuzz SCALE decode of `UserProof` and ledger `record_vote` / `record_trust` calls.
#![no_main]

use codec::Decode;
use coali_fuzz::LedgerCall;
use libfuzzer_sys::fuzz_target;
use pallet_coali_ledger::{TrustAction, UserProof, VoteKind};
use sp_runtime::{AccountId32, MultiSignature};

type Proof = UserProof<MultiSignature>;

fuzz_target!(|data: &[u8]| {
	// 1) Raw UserProof (Classic / Hybrid).
	let _ = Proof::decode(&mut &data[..]);

	// 2) Full Call variants — decode must not panic on garbage.
	let _ = LedgerCall::decode(&mut &data[..]);

	// 3) Structured prefixes: force classic / hybrid layouts so the fuzzer
	//    reaches BoundedVec length checks for ML-DSA sizes.
	if data.len() >= 2 {
		let mut classic = Vec::with_capacity(1 + data.len());
		classic.push(0u8); // UserProof::Classic
		classic.extend_from_slice(data);
		let _ = Proof::decode(&mut &classic[..]);

		let mut hybrid = Vec::with_capacity(1 + data.len());
		hybrid.push(1u8); // UserProof::Hybrid
		hybrid.extend_from_slice(data);
		let _ = Proof::decode(&mut &hybrid[..]);
	}

	// 4) Try decoding as record_vote / record_trust wrappers with a call index prefix.
	// Call index 3 = record_vote, 4 = record_trust (see pallet call_index).
	for idx in [3u8, 4u8, 14u8, 15u8, 16u8, 17u8] {
		let mut buf = Vec::with_capacity(1 + data.len());
		buf.push(idx);
		buf.extend_from_slice(data);
		if let Ok(call) = LedgerCall::decode(&mut &buf[..]) {
			match call {
				LedgerCall::record_vote {
					decision_id: _,
					voter: _,
					commitment: _,
					kind,
					voter_signature,
				} => {
					let _ = (kind == VoteKind::Direct, voter_signature);
				},
				LedgerCall::record_trust {
					truster: _,
					trusted: _,
					category: _,
					action,
					nonce: _,
					truster_signature,
				} => {
					let _ = (
						matches!(action, TrustAction::Give | TrustAction::Revoke),
						truster_signature,
						AccountId32::new([0u8; 32]),
					);
				},
				LedgerCall::record_certified_vote { voter_signature, ticket, .. } => {
					let _ = (voter_signature, ticket.signature, ticket.nonce, ticket.counts_as_national);
				},
				LedgerCall::record_certified_trust { truster_signature, ticket, action, .. } => {
					let _ = (
						truster_signature,
						ticket.map(|t| t.signature),
						matches!(action, TrustAction::Give | TrustAction::Revoke),
					);
				},
				LedgerCall::change_ends_at { ends_at, .. } => {
					let _ = ends_at;
				},
				LedgerCall::seed_catalog_batch { limit } => {
					let _ = limit;
				},
				_ => {},
			}
		}
	}
});
