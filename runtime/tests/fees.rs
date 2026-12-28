//! Fees for ledger calls and validator rewards, in dollars.

use codec::Encode;
use coali_runtime::{
	fee_after_pq_discount, AccountId, BuildStorage, Runtime, RuntimeCall, RuntimeGenesisConfig, Signature,
	TxExtension, UncheckedExtrinsic, UNIT,
};
use frame_support::dispatch::GetDispatchInfo;
use pallet_coali_ledger::UserProof;
use sp_core::sr25519;
use sp_runtime::{traits::TransactionExtension, MultiSignature};

fn usd(fee: u128) -> f64 {
	fee as f64 / UNIT as f64 * 0.2469
}

fn classic_proof() -> UserProof<MultiSignature> {
	UserProof::Classic(MultiSignature::Sr25519(sr25519::Signature::from_raw([0; 64])))
}

fn hybrid_proof() -> UserProof<MultiSignature> {
	let pk = pallet_coali_ledger::MlDsa65Public::try_from(vec![1u8; pallet_coali_ledger::ML_DSA_65_PK_LEN])
		.expect("pk length");
	let sig = pallet_coali_ledger::MlDsa65Signature::try_from(vec![2u8; pallet_coali_ledger::ML_DSA_65_SIG_LEN])
		.expect("sig length");
	UserProof::Hybrid { classic: MultiSignature::Sr25519(sr25519::Signature::from_raw([0; 64])), mldsa_pk: pk, mldsa_sig: sig }
}

fn extensions(pq: pallet_pq_keys::CheckPqSignature<Runtime>) -> TxExtension {
	(
		frame_system::AuthorizeCall::<Runtime>::new(),
		frame_system::CheckNonZeroSender::<Runtime>::new(),
		frame_system::CheckSpecVersion::<Runtime>::new(),
		frame_system::CheckTxVersion::<Runtime>::new(),
		pq,
		frame_system::CheckGenesis::<Runtime>::new(),
		frame_system::CheckEra::<Runtime>::from(sp_runtime::generic::Era::immortal()),
		frame_system::CheckNonce::<Runtime>::from(0u32),
		frame_system::CheckWeight::<Runtime>::new(),
		coali_runtime::ChargeTransactionPayment::from(0),
		frame_metadata_hash_extension::CheckMetadataHash::<Runtime>::new(false),
		frame_system::WeightReclaim::<Runtime>::new(),
	)
}

struct Quoted {
	len: u32,
	pq: u32,
	weight: u64,
	fee: u128,
}

fn quote(call: RuntimeCall, pq: pallet_pq_keys::CheckPqSignature<Runtime>) -> Quoted {
	let expected_pq = coali_runtime::call_pq_bytes(&call)
		.saturating_add(pallet_pq_keys::pq_signature_bytes(&pq.mldsa_sig));
	let ext = extensions(pq);
	let xt = UncheckedExtrinsic::new_signed(
		call.clone(),
		AccountId::from([9u8; 32]).into(),
		Signature::Sr25519(sr25519::Signature::from_raw([1u8; 64])),
		ext.clone(),
	);
	let len = xt.encoded_size() as u32;
	let info = xt.get_dispatch_info();
	let pq_bytes = coali_runtime::extrinsic_pq_bytes(&xt);
	assert_eq!(pq_bytes, expected_pq, "call walk and CheckPq signature must be the bytes the fee discounts");
	// What `validate` will add on top of the call: CheckPq stores this before Charge runs.
	assert_eq!(ext.weight(&call).ref_time(), info.extension_weight.ref_time());
	let (fee_len, fee_info, fee_pq) = coali_runtime::pq_fee::fee_basis(&call, len, &info, pq_bytes);
	let full = pallet_transaction_payment::Pallet::<Runtime>::compute_fee(fee_len, &fee_info, 0);
	let fee = fee_after_pq_discount(full, fee_len, fee_pq, fee_info.pays_fee);
	Quoted { len, pq: pq_bytes, weight: info.total_weight().ref_time(), fee }
}

#[test]
fn charge_extension_encodes_as_a_compact_tip() {
	assert_eq!(coali_runtime::ChargeTransactionPayment::from(0u128).encode(), codec::Compact(0u128).encode());
}

#[test]
fn a_vote_costs_the_target_fee() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = 246_900;
	g.zooz_economy.target_fee_micro_usd = 50_000;
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		let none = || pallet_pq_keys::CheckPqSignature::<Runtime>::new();
		let vote = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [0; 16],
			voter: AccountId::from([0; 32]),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: classic_proof(),
		});
		let hybrid_vote = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [0; 16],
			voter: AccountId::from([0; 32]),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
		});
		let trust = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust {
			truster: AccountId::from([1; 32]),
			trusted: AccountId::from([2; 32]),
			category: 1,
			action: pallet_coali_ledger::TrustAction::Revoke,
			nonce: 1,
			truster_signature: hybrid_proof(),
		});
		let transfer = RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
			dest: AccountId::from([3u8; 32]).into(),
			value: UNIT,
		});
		let remark = RuntimeCall::System(frame_system::Call::remark { remark: vec![0u8; 100_000] });
		let pq_sig = pallet_pq_keys::MlDsa65Signature::try_from(vec![4u8; pallet_pq_keys::ML_DSA_65_SIG_LEN])
			.expect("sig length");

		let classic = quote(vote, none());
		let hybrid = quote(hybrid_vote, none());
		let trust = quote(trust, none());
		let plain = quote(transfer.clone(), none());
		let with_pq = quote(transfer, pallet_pq_keys::CheckPqSignature::<Runtime>::from_signature(pq_sig));
		let remark = quote(remark, none());

		let length_fee = pallet_zooz_economy::Pallet::<Runtime>::length_fee;
		let length_fee_split = pallet_zooz_economy::Pallet::<Runtime>::length_fee_split;
		println!(
			"classic vote ${:.4} len {} pq {} weight {}",
			usd(classic.fee), classic.len, classic.pq, classic.weight
		);
		println!(
			"hybrid vote  ${:.4} len {} pq {} weight {}",
			usd(hybrid.fee), hybrid.len, hybrid.pq, hybrid.weight
		);
		println!(
			"hybrid trust ${:.4} len {} pq {} weight {}",
			usd(trust.fee), trust.len, trust.pq, trust.weight
		);
		println!(
			"transfer     ${:.4} len {} pq {} weight {}",
			usd(plain.fee), plain.len, plain.pq, plain.weight
		);
		println!(
			"transfer+PQ  ${:.4} len {} pq {} weight {}",
			usd(with_pq.fee), with_pq.len, with_pq.pq, with_pq.weight
		);
		println!(
			"remark 100KB ${:.4} len {} pq {} weight {} length-fee ${:.4}",
			usd(remark.fee),
			remark.len,
			remark.pq,
			remark.weight,
			usd(length_fee(remark.len))
		);

		assert_eq!(classic.pq, 0, "a classic vote has no post-quantum bytes");
		assert!(classic.pq < hybrid.pq, "the hybrid proof is the discounted part");
		assert!(hybrid.pq > 5_000, "ML-DSA pk+sig is about 5.3 KB, got {}", hybrid.pq);
		assert_eq!(trust.pq, hybrid.pq, "a hybrid trust carries the same proof");
		assert!(with_pq.pq > 3_000, "CheckPqSignature is an ML-DSA signature");
		assert_eq!(remark.pq, 0, "a remark has no post-quantum bytes");
		assert_eq!(plain.pq, 0);

		let classic_usd = usd(classic.fee);
		let hybrid_usd = usd(hybrid.fee);
		let trust_usd = usd(trust.fee);
		// Classic stays on the $0.05 target plus a short extrinsic. Hybrid adds about two cents.
		assert!(classic_usd > 0.04 && classic_usd < 0.07, "classic ${classic_usd:.4}");
		assert!((hybrid_usd - 0.077).abs() < 0.002, "hybrid vote ${hybrid_usd:.4}");
		assert!(trust_usd > hybrid_usd, "trust ${trust_usd:.4} vote ${hybrid_usd:.4}");
		assert!(hybrid_usd > classic_usd, "the post-quantum proof is not free");

		// No global cap: the 100 KB remark pays the full per-byte rate, orders of magnitude
		// above a vote, and the same fee `compute_fee` quotes before any discount.
		assert!(remark.len > 100_000);
		assert_eq!(length_fee_split(remark.len, remark.pq), length_fee(remark.len));
		assert!(length_fee(remark.len) > length_fee(512) * 40);
		assert!(usd(remark.fee) > 2.0, "remark ${:.4}", usd(remark.fee));

		// The PQ signature on a transfer is discounted, so it costs less than billing those
		// bytes at the full rate, and more than the same transfer without them.
		let full_pq_len = length_fee(with_pq.len);
		let split_pq_len = length_fee_split(with_pq.len, with_pq.pq);
		assert!(split_pq_len < full_pq_len);
		assert!(with_pq.fee > plain.fee);
		assert!(usd(with_pq.fee) < usd(plain.fee) + 0.05, "PQ transfer ${:.4}", usd(with_pq.fee));
	});
}

#[test]
fn a_certified_vote_costs_the_same_as_a_normal_vote() {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = 246_900;
	g.zooz_economy.target_fee_micro_usd = 50_000;
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		let vote = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [0; 16],
			voter: AccountId::from([0; 32]),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
		});
		let ticket = pallet_coali_ledger::CertifiedVoteTicket {
			nullifier: [1; 32],
			level: 3,
			over_18: true,
			attester: AccountId::from([2; 32]),
			counts_as_national: false,
			gateway_id: 0,
			nonce: 0,
			expires_at: 1,
			signature: hybrid_proof(),
		};
		let certified_call = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote {
			decision_id: [0; 16],
			voter: AccountId::from([0; 32]),
			commitment: [0; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
			ticket,
		});
		let normal = quote(vote.clone(), pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		let certified = quote(certified_call.clone(), pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		assert_eq!(certified.fee, normal.fee, "certified {} normal {}", certified.fee, normal.fee);

		let batch_normal = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![vote.clone()],
		});
		let batch_certified = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![certified_call.clone()],
		});
		let batch_n = quote(batch_normal, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		let batch_c = quote(batch_certified, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		eprintln!(
			"vote fee normal ${:.4} certified ${:.4} | batch normal ${:.4} certified ${:.4}",
			usd(normal.fee),
			usd(certified.fee),
			usd(batch_n.fee),
			usd(batch_c.fee),
		);
		assert_eq!(batch_c.fee, batch_n.fee, "batch certified {} batch normal {}", batch_c.fee, batch_n.fee);

		let vote_b = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
			decision_id: [1; 16],
			voter: AccountId::from([1; 32]),
			commitment: [1; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
		});
		let certified_b = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote {
			decision_id: [1; 16],
			voter: AccountId::from([1; 32]),
			commitment: [1; 32],
			kind: pallet_coali_ledger::VoteKind::Direct,
			voter_signature: hybrid_proof(),
			ticket: pallet_coali_ledger::CertifiedVoteTicket {
				nullifier: [2; 32],
				level: 3,
				over_18: true,
				attester: AccountId::from([2; 32]),
				counts_as_national: false,
				gateway_id: 0,
				nonce: 0,
				expires_at: 1,
				signature: hybrid_proof(),
			},
		});
		let batch2_n = quote(
			RuntimeCall::Utility(pallet_utility::Call::batch { calls: vec![vote.clone(), vote_b] }),
			pallet_pq_keys::CheckPqSignature::<Runtime>::new(),
		);
		let batch2_c = quote(
			RuntimeCall::Utility(pallet_utility::Call::batch {
				calls: vec![certified_call.clone(), certified_b],
			}),
			pallet_pq_keys::CheckPqSignature::<Runtime>::new(),
		);
		assert_eq!(batch2_c.fee, batch2_n.fee, "batch2 certified {} batch2 normal {}", batch2_c.fee, batch2_n.fee);

		let wrap = |inner: RuntimeCall| {
			[
				(
					"proxy",
					RuntimeCall::Proxy(pallet_proxy::Call::proxy {
						real: AccountId::from([3; 32]).into(),
						force_proxy_type: None,
						call: Box::new(inner.clone()),
					}),
				),
				(
					"multisig1",
					RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
						other_signatories: vec![AccountId::from([4; 32])],
						call: Box::new(inner.clone()),
					}),
				),
				(
					"multisig",
					RuntimeCall::Multisig(pallet_multisig::Call::as_multi {
						threshold: 2,
						other_signatories: vec![AccountId::from([4; 32]), AccountId::from([5; 32])],
						maybe_timepoint: None,
						call: Box::new(inner.clone()),
						max_weight: Default::default(),
					}),
				),
				(
					"sudo",
					RuntimeCall::Sudo(pallet_sudo::Call::sudo { call: Box::new(inner.clone()) }),
				),
				(
					"sudo_as",
					RuntimeCall::Sudo(pallet_sudo::Call::sudo_as {
						who: AccountId::from([6; 32]).into(),
						call: Box::new(inner.clone()),
					}),
				),
				(
					"sudo_unchecked_weight",
					RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight {
						call: Box::new(inner),
						weight: Default::default(),
					}),
				),
			]
		};
		for ((name, normal_call), (_, certified_wrapped)) in
			wrap(vote.clone()).into_iter().zip(wrap(certified_call.clone()))
		{
			let n = quote(normal_call, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
			let c = quote(certified_wrapped, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
			eprintln!("{name} fee normal {} certified {}", n.fee, c.fee);
			assert_eq!(c.fee, n.fee, "{name} certified {} normal {}", c.fee, n.fee);
		}

		let trust = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust {
			truster: AccountId::from([1; 32]),
			trusted: AccountId::from([2; 32]),
			category: 1,
			action: pallet_coali_ledger::TrustAction::Give,
			nonce: 0,
			truster_signature: hybrid_proof(),
		});
		let certified_trust = RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_trust {
			truster: AccountId::from([1; 32]),
			trusted: AccountId::from([2; 32]),
			category: 1,
			action: pallet_coali_ledger::TrustAction::Give,
			nonce: 0,
			truster_signature: hybrid_proof(),
			ticket: Some(pallet_coali_ledger::CertifiedTrustTicket {
				nullifier: [3; 32],
				level: 3,
				over_18: true,
				attester: AccountId::from([2; 32]),
				gateway_id: 0,
				nonce: 0,
				expires_at: 1,
				signature: hybrid_proof(),
			}),
		});
		for ((name, normal_call), (_, certified_wrapped)) in
			wrap(trust.clone()).into_iter().zip(wrap(certified_trust.clone()))
		{
			let n = quote(normal_call, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
			let c = quote(certified_wrapped, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
			assert_eq!(c.fee, n.fee, "trust {name} certified {} normal {}", c.fee, n.fee);
		}
		let trust_n = quote(trust, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		let trust_c = quote(certified_trust, pallet_pq_keys::CheckPqSignature::<Runtime>::new());
		assert_eq!(trust_c.fee, trust_n.fee, "trust certified {} normal {}", trust_c.fee, trust_n.fee);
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
