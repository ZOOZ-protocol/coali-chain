//! Runtime 218 fee settlement: three levels, failure refund, stale oracle, burns.

use codec::Encode;
use coali_runtime::{
	protocol_fee, AccountId, Balances, BuildStorage, ChargeTransactionPayment, CoaliLedger, Identity,
	Runtime, RuntimeCall, RuntimeEvent, RuntimeGenesisConfig, RuntimeOrigin, System, UNIT,
};
use frame_support::{
	assert_ok,
	dispatch::{GetDispatchInfo, PostDispatchInfo},
	BoundedVec,
};
use pallet_coali_ledger::{CertifiedVoteTicket, UserProof, VoteKind};
use sp_core::{sr25519, Pair};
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

fn remark() -> RuntimeCall {
	RuntimeCall::System(frame_system::Call::remark { remark: b"x".to_vec() })
}

fn if_else_certified() -> RuntimeCall {
	RuntimeCall::Utility(pallet_utility::Call::if_else {
		main: Box::new(certified(0)),
		fallback: Box::new(remark()),
	})
}

const START_MS: u64 = 1_800_000_000_000;
const ENDS_MS: u64 = START_MS + 7_200_000;
const D1: [u8; 16] = [1; 16];
const D_MULTI: [u8; 16] = [2; 16];
const CONTENT: &[u8] = br#"{"options":[{"id":"no","text":"No"},{"id":"yes","text":"Yes"}],"question":"Q?"}"#;

fn key(path: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(path, None).expect("valid derivation path")
}
fn acc(p: &sr25519::Pair) -> AccountId {
	AccountId::from(p.public().0)
}
fn app() -> AccountId {
	acc(&key("//app"))
}
fn gateway() -> AccountId {
	acc(&key("//gateway"))
}
fn bounded(bytes: &[u8]) -> BoundedVec<u8, frame_support::traits::ConstU32<8192>> {
	bytes.to_vec().try_into().unwrap()
}

fn ready() -> sp_io::TestExternalities {
	let mut g = RuntimeGenesisConfig::default();
	g.zooz_economy.price_micro_usd = PRICE;
	g.zooz_economy.target_fee_micro_usd = 50_000;
	g.balances.balances = vec![
		(payer(), 10_000 * UNIT),
		(app(), 10_000 * UNIT),
		(gateway(), 10_000 * UNIT),
	];
	g.coali_ledger.attesters = vec![app(), gateway()];
	g.proof_of_trust.identity_attesters = vec![app(), gateway()];
	let mut ext: sp_io::TestExternalities = g.build_storage().unwrap().into();
	ext.execute_with(|| {
		System::set_block_number(1);
		pallet_timestamp::Now::<Runtime>::put(START_MS);
		pallet_zooz_economy::LastOracleUpdate::<Runtime>::put(1u32);
		assert_ok!(CoaliLedger::set_electorate(RuntimeOrigin::signed(app()), app(), 1_000));
		assert_ok!(CoaliLedger::set_electorate(RuntimeOrigin::signed(gateway()), gateway(), 1_000));
		assert_ok!(Identity::approve_kyc_gateway(
			RuntimeOrigin::root(),
			1,
			gateway(),
			b"ZOOZ".to_vec().try_into().unwrap(),
			1
		));
		assert_ok!(CoaliLedger::register_decision(
			RuntimeOrigin::signed(app()),
			D1,
			bounded(CONTENT),
			21,
			ENDS_MS,
			100
		));
	});
	ext
}

fn signed_plain_vote(decision: [u8; 16], seed: &str, commitment: [u8; 32]) -> RuntimeCall {
	let pair = key(&format!("//{seed}"));
	let voter = acc(&pair);
	let payload = CoaliLedger::vote_payload(&decision, &voter, &commitment, VoteKind::Direct);
	RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote {
		decision_id: decision,
		voter,
		commitment,
		kind: VoteKind::Direct,
		voter_signature: UserProof::Classic(MultiSignature::Sr25519(pair.sign(&payload))),
	})
}

fn signed_certified(
	decision: [u8; 16],
	seed: &str,
	nullifier: u8,
	gateway_id: u32,
	issuer: &sr25519::Pair,
) -> RuntimeCall {
	let pair = key(&format!("//{seed}"));
	let voter = acc(&pair);
	let commitment = [nullifier; 32];
	let payload = CoaliLedger::vote_payload(&decision, &voter, &commitment, VoteKind::Direct);
	let mut ticket = CertifiedVoteTicket {
		nullifier: [nullifier; 32],
		level: 3,
		over_18: true,
		attester: acc(issuer),
		counts_as_national: false,
		gateway_id,
		nonce: 0,
		expires_at: START_MS + 3_600_000,
		signature: UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&[0u8; 1]))),
	};
	let ticket_payload = CoaliLedger::certified_vote_ticket_payload(&decision, &voter, &ticket);
	ticket.signature = UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&ticket_payload)));
	RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote {
		decision_id: decision,
		voter,
		commitment,
		kind: VoteKind::Direct,
		voter_signature: UserProof::Classic(MultiSignature::Sr25519(pair.sign(&payload))),
		ticket,
	})
}

fn charge_as(who: AccountId, call: &RuntimeCall) -> (u128, bool) {
	let ext = extensions_none();
	let xt = coali_runtime::UncheckedExtrinsic::new_signed(
		call.clone(),
		who.clone().into(),
		coali_runtime::Signature::Sr25519(sp_core::sr25519::Signature::from_raw([1u8; 64])),
		ext,
	);
	let len = xt.encoded_size();
	let info = xt.get_dispatch_info();
	let pay = ChargeTransactionPayment::from(0);
	let origin = RuntimeOrigin::signed(who.clone());
	let validated = pay
		.clone()
		.validate(
			origin.clone(),
			call,
			&info,
			len,
			(),
			&sp_runtime::traits::TxBaseImplication(()),
			TransactionSource::External,
		)
		.expect("validate");
	let pre = pay.prepare(validated.1, &origin, call, &info, len).expect("prepare");
	System::set_extrinsic_index(0);
	let dispatched = call.clone().dispatch(origin);
	let ok = dispatched.is_ok();
	let result = dispatched.map(|_| ()).map_err(|e| e.error);
	ChargeTransactionPayment::post_dispatch_details(
		pre,
		&info,
		&PostDispatchInfo { actual_weight: None, pays_fee: Default::default() },
		len,
		&result,
	)
	.expect("settle");
	let paid = System::events()
		.iter()
		.rev()
		.find_map(|record| match &record.event {
			RuntimeEvent::TransactionPayment(
				pallet_transaction_payment::Event::TransactionFeePaid { actual_fee, .. },
			) => Some(*actual_fee),
			_ => None,
		})
		.expect("TransactionFeePaid");
	(paid, ok)
}

#[test]
fn if_else_with_a_certified_vote_is_refused() {
	ext().execute_with(|| {
		let call = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![remark(), if_else_certified()],
		});
		assert!(protocol_fee::protocol_inside_if_else(&call));
		let info = call.get_dispatch_info();
		let err = ChargeTransactionPayment::from(0)
			.validate(
				RuntimeOrigin::signed(payer()),
				&call,
				&info,
				call.encoded_size() + 100,
				(),
				&sp_runtime::traits::TxBaseImplication(()),
				TransactionSource::External,
			)
			.err()
			.expect("if_else certified vote must be refused");
		assert_eq!(err, TransactionValidityError::Invalid(InvalidTransaction::Custom(219)));
	});
}

fn multi_of(who: &AccountId, other: AccountId) -> (AccountId, Vec<AccountId>) {
	let mut signatories = vec![who.clone(), other.clone()];
	signatories.sort();
	let multi = pallet_multisig::Pallet::<Runtime>::multi_account_id(&signatories, 1);
	(multi, vec![other])
}

#[test]
fn wrapped_certified_votes_keep_their_level_price() {
	ready().execute_with(|| {
		let other = AccountId::from([8u8; 32]);
		let (multi, others) = multi_of(&app(), other);
		assert_ok!(CoaliLedger::add_attester(RuntimeOrigin::root(), multi.clone()));
		assert_ok!(CoaliLedger::set_electorate(RuntimeOrigin::signed(app()), multi.clone(), 1_000));
		assert_ok!(CoaliLedger::register_decision(
			RuntimeOrigin::signed(multi.clone()),
			D_MULTI,
			bounded(CONTENT),
			21,
			ENDS_MS,
			100
		));

		let app_pair = key("//app");
		let gw_pair = key("//gateway");
		let l2 = signed_certified(D_MULTI, "wrap-l2", 11, 0, &app_pair);
		let l3 = signed_certified(D_MULTI, "wrap-l3", 12, 1, &gw_pair);
		let wrapped_l2 = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![
				remark(),
				RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
					other_signatories: others.clone(),
					call: Box::new(l2),
				}),
			],
		});
		let wrapped_l3 = RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
			other_signatories: others,
			call: Box::new(l3),
		});
		let flat2 = pallet_zooz_economy::Pallet::<Runtime>::level2_fee();
		let flat3 = pallet_zooz_economy::Pallet::<Runtime>::level3_fee();

		let (paid_l2, ok_l2) = charge_as(app(), &wrapped_l2);
		assert!(ok_l2, "wrapped level 2 vote must succeed");
		assert!(paid_l2 >= flat2, "wrapped level 2 paid ${:.4}", usd(paid_l2));
		assert!((usd(flat2) - 0.20).abs() < 0.0001);

		let (paid_l3, ok_l3) = charge_as(app(), &wrapped_l3);
		assert!(ok_l3, "wrapped level 3 vote must succeed");
		assert_eq!(paid_l3, flat3, "wrapped level 3 paid ${:.4}", usd(paid_l3));
		assert!((usd(paid_l3) - 0.50).abs() < 0.0001);
	});
}

fn signed_quote_and_pay(who: AccountId, call: RuntimeCall) -> (u128, u128, bool) {
	let ext = extensions_none();
	let xt = coali_runtime::UncheckedExtrinsic::new_signed(
		call.clone(),
		who.clone().into(),
		coali_runtime::Signature::Sr25519(sp_core::sr25519::Signature::from_raw([1u8; 64])),
		ext,
	);
	let len = xt.encoded_size();
	let info = xt.get_dispatch_info();
	let pq = coali_runtime::extrinsic_pq_bytes(&xt);
	let quote = protocol_fee::success_fee(&call, len as u32, &info, pq);
	let (paid, ok) = charge_as(who, &call);
	(quote, paid, ok)
}

fn extensions_none() -> coali_runtime::TxExtension {
	(
		frame_system::AuthorizeCall::<Runtime>::new(),
		frame_system::CheckNonZeroSender::<Runtime>::new(),
		frame_system::CheckSpecVersion::<Runtime>::new(),
		frame_system::CheckTxVersion::<Runtime>::new(),
		pallet_pq_keys::CheckPqSignature::<Runtime>::new(),
		frame_system::CheckGenesis::<Runtime>::new(),
		frame_system::CheckEra::<Runtime>::from(sp_runtime::generic::Era::immortal()),
		frame_system::CheckNonce::<Runtime>::from(0u32),
		frame_system::CheckWeight::<Runtime>::new(),
		ChargeTransactionPayment::from(0),
		frame_metadata_hash_extension::CheckMetadataHash::<Runtime>::new(false),
		frame_system::WeightReclaim::<Runtime>::new(),
	)
}

#[test]
fn payment_quote_matches_the_paid_fee() {
	ready().execute_with(|| {
		let transfer = RuntimeCall::Balances(pallet_balances::Call::transfer_keep_alive {
			dest: AccountId::from([3u8; 32]).into(),
			value: UNIT,
		});
		let (quote, paid, ok) = signed_quote_and_pay(payer(), transfer);
		assert!(ok, "transfer must succeed");
		assert_eq!(quote, paid, "transfer quote {quote} paid {paid}");

		let app_pair = key("//app");
		let gw_pair = key("//gateway");
		let vote = signed_plain_vote(D1, "quote-vote", [21; 32]);
		let l2 = signed_certified(D1, "quote-l2", 22, 0, &app_pair);
		let l3 = signed_certified(D1, "quote-l3", 23, 1, &gw_pair);
		let mixed = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![
				signed_plain_vote(D1, "quote-mix-vote", [24; 32]),
				signed_certified(D1, "quote-mix-l2", 25, 0, &app_pair),
				signed_certified(D1, "quote-mix-l3", 26, 1, &gw_pair),
			],
		});
		for (name, call) in [("vote", vote), ("level2", l2), ("level3", l3), ("mixed", mixed)] {
			let (quote, paid, ok) = signed_quote_and_pay(app(), call);
			assert!(ok, "{name} must succeed");
			assert_eq!(quote, paid, "{name} quote {quote} paid {paid}");
		}
	});
}

fn validate_call(who: AccountId, call: &RuntimeCall) -> Result<(), TransactionValidityError> {
	let info = call.get_dispatch_info();
	ChargeTransactionPayment::from(0)
		.validate(
			RuntimeOrigin::signed(who),
			call,
			&info,
			call.encoded_size() + 100,
			(),
			&sp_runtime::traits::TxBaseImplication(()),
			TransactionSource::External,
		)
		.map(|_| ())
}

fn assert_custom(who: AccountId, call: &RuntimeCall, code: u8) {
	let err = validate_call(who, call).expect_err("certified call in a partial wrapper must be refused");
	assert_eq!(err, TransactionValidityError::Invalid(InvalidTransaction::Custom(code)));
}

#[test]
fn certified_votes_are_refused_in_partial_batches_and_open_multisig() {
	ready().execute_with(|| {
		let certified_vote = signed_certified(D1, "refuse-l2", 31, 0, &key("//app"));
		let batch = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![certified_vote.clone()],
		});
		assert!(protocol_fee::protocol_in_partial_batch_or_open_multisig(&batch));
		assert_custom(app(), &batch, 220);

		let force = RuntimeCall::Utility(pallet_utility::Call::force_batch {
			calls: vec![certified_vote.clone()],
		});
		assert_custom(app(), &force, 220);

		let nested = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![RuntimeCall::Utility(pallet_utility::Call::force_batch {
				calls: vec![certified_vote.clone()],
			})],
		});
		assert_custom(app(), &nested, 220);

		let proxied = RuntimeCall::Proxy(pallet_proxy::Call::proxy {
			real: app().into(),
			force_proxy_type: None,
			call: Box::new(certified_vote.clone()),
		});
		assert_custom(app(), &proxied, 220);

		let proxied_announced = RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced {
			delegate: app().into(),
			real: app().into(),
			force_proxy_type: None,
			call: Box::new(certified_vote.clone()),
		});
		assert_custom(app(), &proxied_announced, 220);

		let sudo = RuntimeCall::Sudo(pallet_sudo::Call::sudo { call: Box::new(certified_vote.clone()) });
		assert_custom(app(), &sudo, 220);
		let sudo_as = RuntimeCall::Sudo(pallet_sudo::Call::sudo_as {
			who: app().into(),
			call: Box::new(certified_vote.clone()),
		});
		assert_custom(app(), &sudo_as, 220);
		let sudo_weight = RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight {
			call: Box::new(certified_vote.clone()),
			weight: frame_support::weights::Weight::zero(),
		});
		assert_custom(app(), &sudo_weight, 220);

		let dispatch_as = RuntimeCall::Utility(pallet_utility::Call::dispatch_as {
			as_origin: Box::new(coali_runtime::OriginCaller::system(frame_system::RawOrigin::Signed(
				app(),
			))),
			call: Box::new(certified_vote.clone()),
		});
		assert_custom(app(), &dispatch_as, 220);

		let open_multi = RuntimeCall::Multisig(pallet_multisig::Call::as_multi {
			threshold: 2,
			other_signatories: vec![AccountId::from([8u8; 32]), AccountId::from([7u8; 32])],
			maybe_timepoint: None,
			call: Box::new(certified_vote),
			max_weight: frame_support::weights::Weight::zero(),
		});
		assert_custom(app(), &open_multi, 220);
	});
}

#[test]
fn batch_all_certified_votes_pay_their_levels_and_the_remark_weight() {
	ready().execute_with(|| {
		let app_pair = key("//app");
		let gw_pair = key("//gateway");
		let batch = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![
				signed_certified(D1, "all-l2", 32, 0, &app_pair),
				signed_certified(D1, "all-l3", 33, 1, &gw_pair),
				remark(),
			],
		});
		assert!(!protocol_fee::protocol_in_partial_batch_or_open_multisig(&batch));
		let (quote, paid, ok) = signed_quote_and_pay(app(), batch);
		assert!(ok, "batch_all certified votes must succeed");
		assert_eq!(quote, paid, "batch_all quote {quote} paid {paid}");
		let flat2 = pallet_zooz_economy::Pallet::<Runtime>::level2_fee();
		let flat3 = pallet_zooz_economy::Pallet::<Runtime>::level3_fee();
		assert!(paid > flat2 + flat3, "remark weight must be added");
		assert!((usd(flat2) - 0.20).abs() < 0.0001);
		assert!((usd(flat3) - 0.50).abs() < 0.0001);
		assert!(usd(paid) > 0.70 && usd(paid) < 0.90, "batch_all paid ${:.4}", usd(paid));
	});
}

#[test]
fn failed_certified_vote_in_batch_all_keeps_only_the_weight_fee() {
	ready().execute_with(|| {
		let app_pair = key("//app");
		let batch = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![
				signed_certified([9; 16], "all-fail", 34, 0, &app_pair),
				remark(),
			],
		});
		let success = {
			let info = batch.get_dispatch_info();
			protocol_fee::success_fee(&batch, (batch.encoded_size() + 100) as u32, &info, 0)
		};
		let (paid, ok) = charge_as(app(), &batch);
		assert!(!ok, "batch_all must fail when the certified vote fails");
		assert!(paid < success, "failed batch_all paid {paid} success {success}");
		assert!(usd(paid) > 0.04 && usd(paid) < 0.20, "failed batch_all paid ${:.4}", usd(paid));
	});
}

#[test]
fn level1_batch_with_an_uncertified_vote_stays_allowed() {
	ready().execute_with(|| {
		let batch = RuntimeCall::Utility(pallet_utility::Call::batch {
			calls: vec![remark(), signed_plain_vote(D1, "plain-batch", [35; 32])],
		});
		assert!(!protocol_fee::protocol_in_partial_batch_or_open_multisig(&batch));
		assert!(validate_call(app(), &batch).is_ok());
		let (paid, ok) = charge_as(app(), &batch);
		assert!(ok, "level 1 batch must succeed");
		assert!(paid > 0);
	});
}

fn assert_weight_only(paid: u128, ok: bool, success: u128, label: &str) {
	assert!(!ok, "{label} must fail when the certified vote fails");
	assert!(paid > 0 && paid < success, "{label} paid {paid} success {success}");
	assert!(usd(paid) < 0.20, "{label} paid ${:.4}", usd(paid));
}

fn success_of(call: &RuntimeCall) -> u128 {
	let info = call.get_dispatch_info();
	protocol_fee::success_fee(call, (call.encoded_size() + 100) as u32, &info, 0)
}

#[test]
fn allowed_wrappers_relay_certified_failure_and_keep_the_flat_on_success() {
	ready().execute_with(|| {
		let app_pair = key("//app");
		let flat2 = pallet_zooz_economy::Pallet::<Runtime>::level2_fee();

		let ok_vote = signed_certified(D1, "allow-ok", 41, 0, &app_pair);
		let fail_vote = signed_certified([9; 16], "allow-fail", 42, 0, &app_pair);

		let batch_ok = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![ok_vote.clone()],
		});
		let (quote, paid, ok) = signed_quote_and_pay(app(), batch_ok);
		assert!(ok, "batch_all success");
		assert_eq!(quote, paid);
		assert_eq!(paid, flat2);

		let batch_fail = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: vec![fail_vote.clone()],
		});
		let (paid, ok) = charge_as(app(), &batch_fail);
		assert_weight_only(paid, ok, success_of(&batch_fail), "batch_all");

		let other = AccountId::from([8u8; 32]);
		let (multi, others) = multi_of(&app(), other);
		assert_ok!(CoaliLedger::add_attester(RuntimeOrigin::root(), multi.clone()));
		assert_ok!(CoaliLedger::set_electorate(RuntimeOrigin::signed(app()), multi.clone(), 1_000));
		assert_ok!(CoaliLedger::register_decision(
			RuntimeOrigin::signed(multi.clone()),
			D_MULTI,
			bounded(CONTENT),
			21,
			ENDS_MS,
			100
		));
		let multi_ok = RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
			other_signatories: others.clone(),
			call: Box::new(signed_certified(D_MULTI, "multi-ok", 43, 0, &app_pair)),
		});
		let (quote, paid, ok) = signed_quote_and_pay(app(), multi_ok);
		assert!(ok, "as_multi_threshold_1 success");
		assert_eq!(quote, paid);
		assert_eq!(paid, flat2);

		let multi_fail = RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
			other_signatories: others,
			call: Box::new(signed_certified([9; 16], "multi-fail", 44, 0, &app_pair)),
		});
		let (paid, ok) = charge_as(app(), &multi_fail);
		assert_weight_only(paid, ok, success_of(&multi_fail), "as_multi_threshold_1");

		let derived = pallet_utility::derivative_account_id(app(), 1);
		assert_ok!(CoaliLedger::add_attester(RuntimeOrigin::root(), derived.clone()));
		assert_ok!(CoaliLedger::set_electorate(RuntimeOrigin::signed(app()), derived.clone(), 1_000));
		let d_derived = [3; 16];
		assert_ok!(CoaliLedger::register_decision(
			RuntimeOrigin::signed(derived),
			d_derived,
			bounded(CONTENT),
			21,
			ENDS_MS,
			100
		));
		let deriv_ok = RuntimeCall::Utility(pallet_utility::Call::as_derivative {
			index: 1,
			call: Box::new(signed_certified(d_derived, "deriv-ok", 45, 0, &app_pair)),
		});
		let (quote, paid, ok) = signed_quote_and_pay(app(), deriv_ok);
		assert!(ok, "as_derivative success");
		assert_eq!(quote, paid);
		assert_eq!(paid, flat2);

		let deriv_fail = RuntimeCall::Utility(pallet_utility::Call::as_derivative {
			index: 1,
			call: Box::new(signed_certified([9; 16], "deriv-fail", 46, 0, &app_pair)),
		});
		let (paid, ok) = charge_as(app(), &deriv_fail);
		assert_weight_only(paid, ok, success_of(&deriv_fail), "as_derivative");

		let fallible_ok = RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible {
			as_origin: Box::new(coali_runtime::OriginCaller::system(frame_system::RawOrigin::Signed(
				app(),
			))),
			call: Box::new(signed_certified(D1, "fall-ok", 47, 0, &app_pair)),
		});
		assert!(validate_call(app(), &fallible_ok).is_ok());
		let quote = success_of(&fallible_ok);
		let (paid, ok) = charge_root(app(), &fallible_ok);
		assert!(ok, "dispatch_as_fallible success");
		assert_eq!(quote, paid);
		assert_eq!(paid, flat2);

		let fallible_fail = RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible {
			as_origin: Box::new(coali_runtime::OriginCaller::system(frame_system::RawOrigin::Signed(
				app(),
			))),
			call: Box::new(signed_certified([9; 16], "fall-fail", 48, 0, &app_pair)),
		});
		let (paid, ok) = charge_root(app(), &fallible_fail);
		assert_weight_only(paid, ok, success_of(&fallible_fail), "dispatch_as_fallible");

		let weighted_fail = RuntimeCall::Utility(pallet_utility::Call::with_weight {
			call: Box::new(signed_certified(D1, "weight-fail", 49, 0, &app_pair)),
			weight: frame_support::weights::Weight::zero(),
		});
		assert!(validate_call(app(), &weighted_fail).is_ok());
		let (paid, ok) = charge_root(app(), &weighted_fail);
		assert_weight_only(paid, ok, success_of(&weighted_fail), "with_weight");
	});
}

fn charge_root(payer: AccountId, call: &RuntimeCall) -> (u128, bool) {
	let ext = extensions_none();
	let xt = coali_runtime::UncheckedExtrinsic::new_signed(
		call.clone(),
		payer.clone().into(),
		coali_runtime::Signature::Sr25519(sp_core::sr25519::Signature::from_raw([1u8; 64])),
		ext,
	);
	let len = xt.encoded_size();
	let info = xt.get_dispatch_info();
	let pay = ChargeTransactionPayment::from(0);
	let signed = RuntimeOrigin::signed(payer);
	let validated = pay
		.clone()
		.validate(
			signed.clone(),
			call,
			&info,
			len,
			(),
			&sp_runtime::traits::TxBaseImplication(()),
			TransactionSource::External,
		)
		.expect("validate");
	let pre = pay.prepare(validated.1, &signed, call, &info, len).expect("prepare");
	System::set_extrinsic_index(0);
	let dispatched = call.clone().dispatch(RuntimeOrigin::root());
	let ok = dispatched.is_ok();
	let result = dispatched.map(|_| ()).map_err(|e| e.error);
	ChargeTransactionPayment::post_dispatch_details(
		pre,
		&info,
		&PostDispatchInfo { actual_weight: None, pays_fee: Default::default() },
		len,
		&result,
	)
	.expect("settle");
	let paid = System::events()
		.iter()
		.rev()
		.find_map(|record| match &record.event {
			RuntimeEvent::TransactionPayment(
				pallet_transaction_payment::Event::TransactionFeePaid { actual_fee, .. },
			) => Some(*actual_fee),
			_ => None,
		})
		.expect("TransactionFeePaid");
	(paid, ok)
}
