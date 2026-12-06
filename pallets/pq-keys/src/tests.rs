use crate::{
	extension_message, mock::*, register_payload, verify_ml_dsa_65, AccountPqKeys, AttesterPqRequired,
	CheckPqSignature, Error, Event, MlDsa65Public, MlDsa65Signature, ML_DSA_65_PK_LEN, ML_DSA_65_SIG_LEN,
};
use codec::Encode;
use frame_support::{assert_noop, assert_ok, dispatch::GetDispatchInfo};
use fips204::ml_dsa_65;
use fips204::traits::{SerDes, Signer as MlDsaSigner};
use sp_runtime::{
	traits::{Hash as HashT, TransactionExtension, TxBaseImplication},
	transaction_validity::{InvalidTransaction, TransactionSource, TransactionValidityError},
	DispatchError,
};

fn mldsa_keypair() -> (ml_dsa_65::PublicKey, ml_dsa_65::PrivateKey) {
	ml_dsa_65::try_keygen().expect("keygen")
}

fn bv_pk(pk: &[u8; ML_DSA_65_PK_LEN]) -> MlDsa65Public {
	pk.to_vec().try_into().expect("pk len")
}

fn bv_sig(sig: &[u8; ML_DSA_65_SIG_LEN]) -> MlDsa65Signature {
	sig.to_vec().try_into().expect("sig len")
}

fn register_signed(
	who_seed: &str,
	pk: &ml_dsa_65::PublicKey,
	sk: &ml_dsa_65::PrivateKey,
	old_sk: Option<&ml_dsa_65::PrivateKey>,
) {
	let who = account(&pair(who_seed));
	let pk_bytes = pk.clone().into_bytes();
	let payload = register_payload(&ChainTag::get(), &who, &pk_bytes);
	let sig = sk.try_sign(&payload, &[]).expect("sign");
	let old = old_sk.map(|osk| {
		let s = osk.try_sign(&payload, &[]).expect("old sign");
		bv_sig(&s)
	});
	assert_ok!(PqKeys::register_pq_key(
		RuntimeOrigin::signed(who),
		bv_pk(&pk_bytes),
		bv_sig(&sig),
		old,
	));
}

#[test]
fn register_first_key_ok() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		let pk_bytes = pk.into_bytes();
		let who = account(&pair("Alice"));
		let payload = register_payload(&ChainTag::get(), &who, &pk_bytes);
		let sig = sk.try_sign(&payload, &[]).expect("sign");
		assert_ok!(PqKeys::register_pq_key(
			RuntimeOrigin::signed(who.clone()),
			bv_pk(&pk_bytes),
			bv_sig(&sig),
			None,
		));
		assert_eq!(AccountPqKeys::<Test>::get(&who).unwrap(), bv_pk(&pk_bytes));
		System::assert_last_event(RuntimeEvent::PqKeys(Event::PqKeyRegistered {
			who,
			pk_hash: <sp_runtime::traits::BlakeTwo256 as HashT>::hash(&pk_bytes),
		}));
	});
}

#[test]
fn register_rejects_bad_sig_and_wrong_chain_tag_payload() {
	new_test_ext().execute_with(|| {
		let who = account(&pair("Alice"));
		let (pk, sk) = mldsa_keypair();
		let pk_bytes = pk.into_bytes();
		// Sign with wrong chain tag → verify on-chain fails.
		let payload = register_payload(b"coali-99", &who, &pk_bytes);
		let sig = sk.try_sign(&payload, &[]).expect("sign");
		assert_noop!(
			PqKeys::register_pq_key(
				RuntimeOrigin::signed(who),
				bv_pk(&pk_bytes),
				bv_sig(&sig),
				None,
			),
			Error::<Test>::BadMlDsaSignature
		);
	});
}

#[test]
fn rotate_requires_old_key_sig() {
	new_test_ext().execute_with(|| {
		let (pk1, sk1) = mldsa_keypair();
		register_signed("Alice", &pk1, &sk1, None);

		let (pk2, sk2) = mldsa_keypair();
		let who = account(&pair("Alice"));
		let pk_bytes = pk2.clone().into_bytes();
		let payload = register_payload(&ChainTag::get(), &who, &pk_bytes);
		let new_sig = sk2.try_sign(&payload, &[]).expect("sign");

		assert_noop!(
			PqKeys::register_pq_key(
				RuntimeOrigin::signed(who.clone()),
				bv_pk(&pk_bytes),
				bv_sig(&new_sig),
				None,
			),
			Error::<Test>::OldKeySignatureRequired
		);

		// Wrong old key.
		let (other_pk, other_sk) = mldsa_keypair();
		let _ = other_pk;
		let bad_old = other_sk.try_sign(&payload, &[]).expect("sign");
		assert_noop!(
			PqKeys::register_pq_key(
				RuntimeOrigin::signed(who.clone()),
				bv_pk(&pk_bytes),
				bv_sig(&new_sig),
				Some(bv_sig(&bad_old)),
			),
			Error::<Test>::BadOldKeySignature
		);

		register_signed("Alice", &pk2, &sk2, Some(&sk1));
		assert_eq!(AccountPqKeys::<Test>::get(&who).unwrap(), bv_pk(&pk_bytes));
	});
}

#[test]
fn force_reset_root_only_then_reregister() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		register_signed("Alice", &pk, &sk, None);
		let who = account(&pair("Alice"));

		assert_noop!(
			PqKeys::force_reset_pq_key(RuntimeOrigin::signed(who.clone()), who.clone()),
			DispatchError::BadOrigin
		);
		assert_ok!(PqKeys::force_reset_pq_key(RuntimeOrigin::root(), who.clone()));
		assert!(!AccountPqKeys::<Test>::contains_key(&who));
		System::assert_last_event(RuntimeEvent::PqKeys(Event::PqKeyForceReset { who: who.clone() }));

		register_signed("Alice", &pk, &sk, None);
		assert!(AccountPqKeys::<Test>::contains_key(&who));
	});
}

fn remark_call(data: Vec<u8>) -> RuntimeCall {
	RuntimeCall::System(frame_system::Call::remark { remark: data })
}

fn validate_ext(
	who: sp_runtime::AccountId32,
	sig: Option<MlDsa65Signature>,
	call: &RuntimeCall,
) -> Result<(), InvalidTransaction> {
	let ext = match sig {
		Some(s) => CheckPqSignature::<Test>::from_signature(s),
		None => CheckPqSignature::<Test>::new(),
	};
	let info = call.get_dispatch_info();
	TransactionExtension::validate(
		&ext,
		RuntimeOrigin::signed(who),
		call,
		&info,
		call.encode().len(),
		(),
		&TxBaseImplication(call),
		TransactionSource::External,
	)
	.map(|_| ())
	.map_err(|e| match e {
		TransactionValidityError::Invalid(i) => i,
		other => panic!("unexpected {other:?}"),
	})
}

#[test]
fn extension_requires_sig_when_registered_and_accepts_valid() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		register_signed("Alice", &pk, &sk, None);
		let who = account(&pair("Alice"));
		let call = remark_call(b"hi".to_vec());
		let implication = TxBaseImplication(&call);
		let msg = extension_message(&ChainTag::get(), &implication);
		let sig = sk.try_sign(&msg, &[]).expect("sign");

		assert_eq!(
			validate_ext(who.clone(), None, &call).unwrap_err(),
			InvalidTransaction::BadProof
		);
		assert_ok!(validate_ext(who.clone(), Some(bv_sig(&sig)), &call));

		// Tampered sig.
		let mut bad = sig;
		bad[0] ^= 0xff;
		assert_eq!(
			validate_ext(who, Some(bv_sig(&bad)), &call).unwrap_err(),
			InvalidTransaction::BadProof
		);
	});
}

/// Invalid ML-DSA is a `validate` (`BadProof`) failure — the path the tx pool
/// uses — not a dispatch/`prepare` failure. Combined with
/// `runtime::tx_extension_order_tests` (CheckPq before CheckWeight /
/// ChargeTransactionPayment) and FRAME's left-to-right extension tuple, a bad
/// proof never reaches fee or weight accounting.
#[test]
fn invalid_mldsa_rejected_at_validate_not_prepare() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		register_signed("Alice", &pk, &sk, None);
		let who = account(&pair("Alice"));
		let call = remark_call(b"fee?".to_vec());
		let implication = TxBaseImplication(&call);
		let msg = extension_message(&ChainTag::get(), &implication);
		let mut bad = sk.try_sign(&msg, &[]).expect("sign");
		bad[0] ^= 0xff;

		let ext = CheckPqSignature::<Test>::from_signature(bv_sig(&bad));
		let info = call.get_dispatch_info();
		let origin = RuntimeOrigin::signed(who);
		let err = TransactionExtension::validate(
			&ext,
			origin.clone(),
			&call,
			&info,
			call.encode().len(),
			(),
			&TxBaseImplication(&call),
			TransactionSource::External,
		)
		.err()
		.expect("invalid ML-DSA must fail validate");
		assert!(matches!(
			err,
			TransactionValidityError::Invalid(InvalidTransaction::BadProof)
		));
		// prepare is only invoked after a successful validate in FRAME's pipeline.
		assert!(
			TransactionExtension::prepare(
				ext,
				(),
				&origin,
				&call,
				&info,
				call.encode().len(),
			)
			.is_ok(),
			"prepare itself is a no-op; rejection must come from validate"
		);
	});
}

#[test]
fn extension_noop_without_registered_key() {
	new_test_ext().execute_with(|| {
		let who = account(&pair("Bob"));
		let call = remark_call(b"x".to_vec());
		assert_ok!(validate_ext(who, None, &call));
	});
}

#[test]
fn extension_rejects_cross_chain_message() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		register_signed("Alice", &pk, &sk, None);
		let who = account(&pair("Alice"));
		let call = remark_call(b"vote".to_vec());
		let implication = TxBaseImplication(&call);
		// Sign as if on another chain.
		let msg = extension_message(b"coali-99", &implication);
		let sig = sk.try_sign(&msg, &[]).expect("sign");
		assert_eq!(
			validate_ext(who, Some(bv_sig(&sig)), &call).unwrap_err(),
			InvalidTransaction::BadProof
		);
		// Local chain message still verifies.
		assert!(verify_ml_dsa_65(
			&pk.into_bytes(),
			&sig,
			&extension_message(b"coali-99", &implication)
		));
	});
}

#[test]
fn utility_batch_one_mldsa_covers_whole_batch() {
	new_test_ext().execute_with(|| {
		let (pk, sk) = mldsa_keypair();
		register_signed("Alice", &pk, &sk, None);
		let who = account(&pair("Alice"));

		let inner = alloc::vec![
			remark_call(b"a".to_vec()),
			remark_call(b"b".to_vec()),
			remark_call(b"c".to_vec()),
		];
		let call = RuntimeCall::Utility(pallet_utility::Call::batch { calls: inner.clone() });
		let implication = TxBaseImplication(&call);
		let msg = extension_message(&ChainTag::get(), &implication);
		let sig = sk.try_sign(&msg, &[]).expect("sign");
		assert_ok!(validate_ext(who.clone(), Some(bv_sig(&sig)), &call));

		// Same sig does not cover a different batch.
		let other = RuntimeCall::Utility(pallet_utility::Call::batch_all {
			calls: alloc::vec![remark_call(b"a".to_vec()), remark_call(b"Z".to_vec())],
		});
		assert_eq!(
			validate_ext(who, Some(bv_sig(&sig)), &other).unwrap_err(),
			InvalidTransaction::BadProof
		);
	});
}

#[test]
fn attester_pq_required_blocks_attester_without_key() {
	new_test_ext().execute_with(|| {
		assert_ok!(PqKeys::set_attester_pq_required(RuntimeOrigin::root(), true));
		assert!(AttesterPqRequired::<Test>::get());

		let ledger = account(&pair("LedgerAttester"));
		let call = remark_call(b"x".to_vec());
		assert_eq!(
			validate_ext(ledger, None, &call).unwrap_err(),
			InvalidTransaction::Custom(1)
		);

		let (pk, sk) = mldsa_keypair();
		register_signed("LedgerAttester", &pk, &sk, None);
		let implication = TxBaseImplication(&call);
		let msg = extension_message(&ChainTag::get(), &implication);
		let sig = sk.try_sign(&msg, &[]).expect("sign");
		assert_ok!(validate_ext(account(&pair("LedgerAttester")), Some(bv_sig(&sig)), &call));

		// Non-attester still free without key.
		assert_ok!(validate_ext(account(&pair("Normie")), None, &call));
	});
}

fn hex_to_vec(s: &str) -> Vec<u8> {
	let s = s.trim().strip_prefix("0x").unwrap_or(s.trim());
	(0..s.len())
		.step_by(2)
		.map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
		.collect()
}

/// Cross-check: signature produced by @noble/post-quantum (docs/pq/test-vector-*.hex) verifies in fips204.
#[test]
fn noble_cross_vector_verifies() {
	let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
	let pk = hex_to_vec(&std::fs::read_to_string(root.join("docs/pq/test-vector-pk.hex")).expect("pk hex"));
	let sig = hex_to_vec(&std::fs::read_to_string(root.join("docs/pq/test-vector-sig.hex")).expect("sig hex"));
	let msg = hex_to_vec("0x636f616c692f70712d63726f73732d766563746f722f7631");
	assert_eq!(pk.len(), ML_DSA_65_PK_LEN);
	assert_eq!(sig.len(), ML_DSA_65_SIG_LEN);
	let mut pk_arr = [0u8; ML_DSA_65_PK_LEN];
	let mut sig_arr = [0u8; ML_DSA_65_SIG_LEN];
	pk_arr.copy_from_slice(&pk);
	sig_arr.copy_from_slice(&sig);
	assert!(
		crate::verify_ml_dsa_65(&pk_arr, &sig_arr, &msg),
		"fips204 rejected a noble-produced ML-DSA-65 signature"
	);
	sig_arr[0] ^= 1;
	assert!(!crate::verify_ml_dsa_65(&pk_arr, &sig_arr, &msg));
}
