//! Stateful dispatch fuzzer for Runtime 217 calls:
//! - `pallet_identity`: `register_app`, `set_app_attester`, `set_app_status`,
//!   `set_app_kyb`, `set_app_identity_attester_approved`, `attest_kyc`, `revoke_kyc`,
//!   `force_revoke_kyc`, `erase_kyc`, `expire_kyc`, `close_app`,
//!   `release_app_attester`, `purge_suspended_kyc`
//! - `pallet_coali_ledger`: `record_certified_vote`, `record_certified_trust`,
//!   `change_ends_at`, `seed_catalog_batch`, `record_vote`, `record_trust`
//! Checks core 217 accounting invariants after arbitrary call sequences.
#![no_main]

use codec::Decode;
use coali_fuzz::{
	new_ledger_ext, FuzzIdentity, FuzzLedger, IdentityCall, LedgerCall, LedgerOrigin, LedgerTest,
};
use frame_support::traits::UnfilteredDispatchable;
use libfuzzer_sys::fuzz_target;
use pallet_coali_ledger::{
	CategoryKind, CertifiedCategoryUse, CertifiedVoteCount, DecisionId, UncertifiedCategoryUse,
	UncertifiedVoteCount, VoteCount,
};
use sp_runtime::AccountId32;

const D_FUZZ: DecisionId = [0x55; 16];

fn actor(selector: u8) -> LedgerOrigin {
	match selector % 5 {
		0 => LedgerOrigin::root(),
		1 => LedgerOrigin::signed(AccountId32::new([42; 32])), // IdentityAttester & LedgerAttester
		2 => LedgerOrigin::signed(AccountId32::new([7; 32])),
		3 => LedgerOrigin::signed(AccountId32::new([8; 32])),
		_ => LedgerOrigin::signed(AccountId32::new([9; 32])),
	}
}

fuzz_target!(|data: &[u8]| {
	if data.len() < 3 {
		return;
	}
	new_ledger_ext().execute_with(|| {
		let app = AccountId32::new([42; 32]);
		let _ = FuzzLedger::add_attester(LedgerOrigin::root(), app.clone());
		let _ = FuzzLedger::set_electorate(LedgerOrigin::signed(app.clone()), app.clone(), 500);
		let _ = FuzzLedger::set_category(
			LedgerOrigin::root(),
			21,
			CategoryKind::Domain,
			None,
			b"justice".to_vec().try_into().unwrap(),
			None,
		);
		let _ = FuzzLedger::register_decision(
			LedgerOrigin::signed(app),
			D_FUZZ,
			br#"{"q":"f","o":["a","b"]}"#.to_vec().try_into().unwrap(),
			21,
			1_800_007_200_000,
			500,
		);

		// Dispatch up to 8 fuzzed calls per run across Identity & CoaliLedger 217 extrinsics.
		let mut cursor = data;
		for _ in 0..8 {
			if cursor.len() < 2 {
				break;
			}
			let tag = cursor[0];
			let who = actor(cursor[1]);
			cursor = &cursor[2..];

			if tag & 1 == 0 {
				if let Ok(icall) = IdentityCall::decode(&mut cursor) {
					let _ = icall.dispatch_bypass_filter(who);
				} else {
					break;
				}
			} else {
				// Force 217 ledger call indices when top bit set, otherwise arbitrary LedgerCall.
				let mut patched = Vec::new();
				let mut slice = if tag & 2 != 0 && !cursor.is_empty() {
					let idx = match tag % 6 {
						0 => 15u8, // record_certified_vote
						1 => 16u8, // record_certified_trust
						2 => 17u8, // change_ends_at
						3 => 3u8,  // record_vote
						4 => 4u8,  // record_trust
						_ => 14u8, // seed_catalog_batch (capped below)
					};
					patched.push(idx);
					patched.extend_from_slice(cursor);
					&patched[..]
				} else {
					cursor
				};

				if let Ok(mut lcall) = LedgerCall::decode(&mut slice) {
					if let LedgerCall::seed_catalog_batch { ref mut limit } = lcall {
						*limit = (*limit % 4).max(1);
					}
					let _ = lcall.dispatch_bypass_filter(who);
				}
				break;
			}
		}

		// Invariant 1: Certified + Uncertified votes must always equal VoteCount on D_FUZZ.
		assert_eq!(
			CertifiedVoteCount::<LedgerTest>::get(D_FUZZ)
				+ UncertifiedVoteCount::<LedgerTest>::get(D_FUZZ),
			VoteCount::<LedgerTest>::get(D_FUZZ),
			"vote count split invariant broken"
		);

		// Invariant 2: CategoryUse(21) == CertifiedCategoryUse(21) + UncertifiedCategoryUse(21).
		assert_eq!(
			CertifiedCategoryUse::<LedgerTest>::get(21)
				+ UncertifiedCategoryUse::<LedgerTest>::get(21),
			pallet_coali_ledger::CategoryUse::<LedgerTest>::get(21),
			"category use split invariant broken"
		);

		// Invariant 3: active_attestations never exceeds MaxAttestationsPerAddress (16).
		for s in [7u8, 8, 9, 42] {
			let a = AccountId32::new([s; 32]);
			assert!(FuzzIdentity::active_attestations(&a).len() <= 16);
		}
	});
});
