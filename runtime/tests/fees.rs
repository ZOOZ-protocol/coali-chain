//! Fees for ledger calls and validator rewards, in dollars.

use coali_runtime::{AccountId, BuildStorage, Runtime, RuntimeCall, RuntimeGenesisConfig, UNIT};
use frame_support::dispatch::GetDispatchInfo;
use sp_core::sr25519;
use sp_runtime::MultiSignature;

#[test]
fn a_vote_costs_the_target_fee() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = 246_900;
	g.zooz_economy.target_fee_micro_usd = 50_000;
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		let call = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [0; 16],
			voter: AccountId::from([0; 32]),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: pallet_coali_ledger::UserProof::Classic(MultiSignature::Sr25519(
				sr25519::Signature::from_raw([0; 64]),
			)),
		});
		let vote_info = call.get_dispatch_info();
		let trust = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust {
			truster: AccountId::from([1; 32]),
			trusted: AccountId::from([2; 32]),
			category: 1,
			action: pallet_coali_ledger::TrustAction::Give,
			nonce: 0,
			truster_signature: pallet_coali_ledger::UserProof::Classic(MultiSignature::Sr25519(
				sr25519::Signature::from_raw([0; 64]),
			)),
		});
		let trust_info = trust.get_dispatch_info();
		// `record_trust` bills the same RocksDb footprint as a vote, plus its own verify.
		let extra = trust_info.total_weight().ref_time().saturating_sub(vote_info.total_weight().ref_time());
		assert!(extra <= 80_000_000, "trust verify is only ~24 µs above a vote, got {extra}");
		// Base extrinsic + signed extensions, measured on the live 211 chain
		// (ExtrinsicSuccess weight minus the call), with CheckPq no longer tripling its db reads.
		const EXTENSION_OVERHEAD: u64 = 675_885_000;
		let project = |call_ref: u64, len: u32| {
			pallet_zooz_economy::Pallet::<Runtime>::weight_fee(call_ref.saturating_add(EXTENSION_OVERHEAD))
				+ pallet_zooz_economy::Pallet::<Runtime>::length_fee(len)
		};
		// 257 bytes: the classic vote included in block 761152. 5514: the hybrid trust in 761190.
		let vote_fee = project(vote_info.total_weight().ref_time(), 257);
		let trust_fee = project(trust_info.total_weight().ref_time(), 5514);
		let vote_usd = vote_fee as f64 / UNIT as f64 * 0.2469;
		let trust_usd = trust_fee as f64 / UNIT as f64 * 0.2469;
		println!("vote ${vote_usd:.4} trust ${trust_usd:.4} (call ref vote {} trust {})", vote_info.total_weight().ref_time(), trust_info.total_weight().ref_time());
		assert!(vote_usd < 0.066, "classic vote ${vote_usd:.4}");
		assert!(trust_usd < 0.066, "hybrid trust ${trust_usd:.4}");
		assert!(trust_usd + 0.005 >= vote_usd, "trust ${trust_usd:.4} should stay next to the vote ${vote_usd:.4}");
	});
}

#[test]
fn each_active_validator_earns_its_monthly_reward_in_dollars() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = 246_900;
	g.zooz_economy.validator_reward_micro_usd = 6_000_000;
	g.zooz_economy.block_reward = 5 * UNIT / 2;
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		let economy = pallet_zooz_economy::Pallet::<Runtime>::reward_at;
		for validators in [1u8, 5, 32] {
			pallet_session::Validators::<Runtime>::put((0..validators).map(|i| AccountId::from([i; 32])).collect::<Vec<_>>());
			let per_block = economy(1);
			// Each validator authors 1/n of the blocks of a 30-day month.
			let per_validator_usd = per_block as f64 / UNIT as f64 * 0.2469 * (30.0 * 14_400.0) / validators as f64;
			assert!((per_validator_usd - 6.0).abs() < 0.01, "{validators} validators: ${per_validator_usd:.4} a month each");
		}
		// About 0.00028 ZOOZ per block with 5 validators: far below the 2.5 ZOOZ cap.
		pallet_session::Validators::<Runtime>::put((0..5u8).map(|i| AccountId::from([i; 32])).collect::<Vec<_>>());
		assert_eq!(economy(1), 281_265);
	});
}
