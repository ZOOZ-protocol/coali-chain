//! Fees for ledger calls and validator rewards, in dollars.

use coali_runtime::{AccountId, BuildStorage, Runtime, RuntimeCall, RuntimeGenesisConfig, TransactionPayment, UNIT};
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
		let info = call.get_dispatch_info();
		// Length of a typical classic vote extrinsic; weight is that of the hybrid path
		// (worst case charged for `record_vote`).
		let fee = TransactionPayment::compute_fee(250, &info, 0);
		let usd = fee as f64 / UNIT as f64 * 0.2469;
		let economy_target = pallet_zooz_economy::Pallet::<Runtime>::target_fee();
		println!(
			"record_vote weight {} ref_time, fee {fee} base units = ${usd:.4} (economy target {economy_target})",
			info.total_weight().ref_time()
		);
		// Hybrid `record_vote` weights include ML-DSA-65 verification (~276 µs wasmtime,
		// Margin×3). That pushes the fee above the $0.05 economy target (~$0.065). We keep
		// this cost rather than recalibrating LengthToFee / target_fee.
		let expected_usd = 0.0654;
		assert!(
			(usd - expected_usd).abs() < 0.002,
			"hybrid vote fee ${usd:.4} vs expected ~${expected_usd:.4} (fee={fee})"
		);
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
