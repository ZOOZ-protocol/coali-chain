//! Runtime 218 fee settlement: three levels, failure refund, stale oracle, burns.

use codec::Encode;
use coali_runtime::{
	protocol_fee, AccountId, Balances, BuildStorage, ChargeTransactionPayment, Runtime, RuntimeCall,
	RuntimeGenesisConfig, RuntimeOrigin, System, UNIT,
};
use frame_support::dispatch::{GetDispatchInfo, PostDispatchInfo};
use sp_runtime::{
	traits::{Dispatchable, TransactionExtension},
	transaction_validity::{InvalidTransaction, TransactionSource, TransactionValidityError},
	MultiSignature,
};

const PRICE: u64 = 246_900;

fn hybrid_proof() -> pallet_coali_ledger::UserProof<MultiSignature> {
	let pk = pallet_coali_ledger::MlDsa65Public::try_from(vec![1u8; pallet_coali_ledger::ML_DSA_65_PK_LEN])
		.expect("pk length");
	let sig = pallet_coali_ledger::MlDsa65Signature::try_from(vec![2u8; pallet_coali_ledger::ML_DSA_65_SIG_LEN])
		.expect("sig length");
	pallet_coali_ledger::UserProof::Hybrid {
		classic: MultiSignature::Sr25519(sp_core::sr25519::Signature::from_raw([0; 64])),
		mldsa_pk: pk,
		mldsa_sig: sig,
	}
}

fn usd(fee: u128) -> f64 {
	fee as f64 / UNIT as f64 * (PRICE as f64 / 1_000_000.0)
}

fn payer() -> AccountId {
	AccountId::from([9u8; 32])
}

fn ext() -> sp_io::TestExternalities {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = PRICE;
	g.zooz_economy.target_fee_micro_usd = 50_000;
	g.balances.balances = vec![(payer(), 10_000 * UNIT)];
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		System::set_block_number(1);
		pallet_zooz_economy::LastOracleUpdate::<Runtime>::put(1u32);
	});
	ext
}

fn certified(gateway_id: u32) -> RuntimeCall {
	RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote {
		decision_id: [0; 16],
		voter: payer(),
		commitment: [0; 32],
		kind: pallet_coali_ledger::VoteKind::Direct,
		voter_signature: hybrid_proof(),
		ticket: pallet_coali_ledger::CertifiedVoteTicket {
			nullifier: [1; 32],
			level: 3,
			over_18: true,
			attester: AccountId::from([2; 32]),
			counts_as_national: false,
			gateway_id,
			nonce: 0,
			expires_at: 1,
			signature: hybrid_proof(),
		},
	})
}

fn charge(call: &RuntimeCall) -> Result<u128, TransactionValidityError> {
	let info = call.get_dispatch_info();
	let len = call.encoded_size() + 100;
	let pay = ChargeTransactionPayment::from(0);
	let origin = RuntimeOrigin::signed(payer());
	let validated = pay.clone().validate(
		origin.clone(),
		call,
		&info,
		len,
		(),
		&sp_runtime::traits::TxBaseImplication(()),
		TransactionSource::External,
	)?;
	let before = Balances::free_balance(payer());
	let pre = pay.prepare(validated.1, &origin, call, &info, len)?;
	let dispatched = call.clone().dispatch(origin);
	let result = dispatched.map(|_| ()).map_err(|e| e.error);
	let post = PostDispatchInfo { actual_weight: None, pays_fee: Default::default() };
	ChargeTransactionPayment::post_dispatch_details(pre, &info, &post, len, &result)?;
	Ok(before.saturating_sub(Balances::free_balance(payer())))
}

#[test]
fn stale_oracle_refuses_level_2_and_keeps_level_1() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = PRICE;
	g.balances.balances = vec![(payer(), 10_000 * UNIT)];
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		System::set_block_number(1);
		assert!(!pallet_zooz_economy::Pallet::<Runtime>::price_fresh());
		let vote = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [0; 16],
			voter: payer(),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
		});
		let pay = ChargeTransactionPayment::from(0);
		let info = vote.get_dispatch_info();
		assert!(pay
			.clone()
			.validate(
				RuntimeOrigin::signed(payer()),
				&vote,
				&info,
				vote.encoded_size() + 100,
				(),
				&sp_runtime::traits::TxBaseImplication(()),
				TransactionSource::External,
			)
			.is_ok());
		let certified = certified(0);
		let info = certified.get_dispatch_info();
		let err = pay
			.validate(
				RuntimeOrigin::signed(payer()),
				&certified,
				&info,
				certified.encoded_size() + 100,
				(),
				&sp_runtime::traits::TxBaseImplication(()),
				TransactionSource::External,
			)
			.err()
			.expect("stale level 2 must be refused");
		assert_eq!(err, TransactionValidityError::Invalid(InvalidTransaction::Custom(218)));
	});
}

#[test]
fn failed_level2_keeps_only_the_normal_weight_fee() {
	ext().execute_with(|| {
		let call = certified(0);
		let info = call.get_dispatch_info();
		let success = protocol_fee::success_fee(&call, (call.encoded_size() + 100) as u32, &info, 0);
		assert!((usd(success) - 0.20).abs() < 0.0001);
		let issued = Balances::total_issuance();
		let paid = charge(&call).expect("charge");
		assert!(paid > 0, "a failed certified vote still pays its weight");
		assert!(usd(paid) > 0.04 && usd(paid) < 0.15, "failed certified vote paid ${:.4}", usd(paid));
		assert!(paid < success);
		assert!(Balances::total_issuance() < issued, "burn must reduce issuance");
		eprintln!("failed level2 paid ${:.4} success ${:.4}", usd(paid), usd(success));
	});
}

#[test]
fn successful_level_prices_match_the_dollar_flats() {
	ext().execute_with(|| {
		pallet_identity::KycGateways::<Runtime>::insert(
			1,
			pallet_identity::KycGateway {
				id: 1,
				key: AccountId::from([7; 32]),
				name: b"zooz".to_vec().try_into().unwrap(),
				anti_duplicate: 1,
				approved: true,
			},
		);
		let l2 = certified(0);
		let l3 = certified(1);
		let info2 = l2.get_dispatch_info();
		let info3 = l3.get_dispatch_info();
		let fee2 = protocol_fee::success_fee(&l2, (l2.encoded_size() + 100) as u32, &info2, 0);
		let fee3 = protocol_fee::success_fee(&l3, (l3.encoded_size() + 100) as u32, &info3, 0);
		assert!((usd(fee2) - 0.20).abs() < 0.0001);
		assert!((usd(fee3) - 0.50).abs() < 0.0001);
		let parts2 = protocol_fee::success_parts(&l2, (l2.encoded_size() + 100) as u32, &info2, 0);
		let parts3 = protocol_fee::success_parts(&l3, (l3.encoded_size() + 100) as u32, &info3, 0);
		assert_eq!(parts2.level2, fee2);
		assert_eq!(parts3.level3, fee3);
	});
}

#[test]
fn admin_price_update_unblocks_level2() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = PRICE;
	g.balances.balances = vec![(payer(), 10_000 * UNIT)];
	let mut storage: sp_io::TestExternalities = g.build_storage().unwrap().into();
	storage.execute_with(|| {
		System::set_block_number(1);
		assert!(!pallet_zooz_economy::Pallet::<Runtime>::price_fresh());
		frame_support::assert_ok!(pallet_zooz_economy::Pallet::<Runtime>::set_price(
			RuntimeOrigin::root(),
			PRICE
		));
		assert!(pallet_zooz_economy::Pallet::<Runtime>::price_fresh());
		let call = certified(0);
		let info = call.get_dispatch_info();
		assert!(ChargeTransactionPayment::from(0)
			.validate(
				RuntimeOrigin::signed(payer()),
				&call,
				&info,
				call.encoded_size() + 100,
				(),
				&sp_runtime::traits::TxBaseImplication(()),
				TransactionSource::External,
			)
			.is_ok());
	});
}
