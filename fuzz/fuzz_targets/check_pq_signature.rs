//! Fuzz `CheckPqSignature`: missing / truncated / replayed / wrong-implication signatures.
#![no_main]

use std::sync::OnceLock;

use coali_fuzz::{
	account, new_pq_ext, pair, remark_call, validate_ext, ChainTag, PqKeys, PqOrigin, RuntimeCall,
};
use fips204::ml_dsa_65;
use fips204::traits::{SerDes, Signer as MlDsaSigner};
use libfuzzer_sys::fuzz_target;
use pallet_pq_keys::{
	extension_message, register_payload, MlDsa65Public, MlDsa65Signature, ML_DSA_65_PK_LEN,
	ML_DSA_65_SIG_LEN,
};
use sp_runtime::traits::TxBaseImplication;

struct Fixture {
	who: sp_runtime::AccountId32,
	pk_bytes: [u8; ML_DSA_65_PK_LEN],
	sk: ml_dsa_65::PrivateKey,
	base_call: RuntimeCall,
	base_sig: [u8; ML_DSA_65_SIG_LEN],
}

fn bv_pk(pk: &[u8; ML_DSA_65_PK_LEN]) -> MlDsa65Public {
	pk.to_vec().try_into().expect("pk len")
}

fn bv_sig(sig: &[u8; ML_DSA_65_SIG_LEN]) -> MlDsa65Signature {
	sig.to_vec().try_into().expect("sig len")
}

fn fixture() -> &'static Fixture {
	static FIX: OnceLock<Fixture> = OnceLock::new();
	FIX.get_or_init(|| {
		let (pk, sk) = ml_dsa_65::try_keygen().expect("keygen");
		let pk_bytes = pk.into_bytes();
		let who = account(&pair("FuzzExt"));
		let base_call = remark_call(b"base".to_vec());
		let implication = TxBaseImplication(&base_call);
		let msg = extension_message(&ChainTag::get(), &implication);
		let base_sig = sk.try_sign(&msg, &[]).expect("sign base");
		Fixture { who, pk_bytes, sk, base_call, base_sig }
	})
}

fn ensure_registered(fix: &Fixture) {
	let payload = register_payload(&ChainTag::get(), &fix.who, &fix.pk_bytes);
	let sig = fix.sk.try_sign(&payload, &[]).expect("sign register");
	let _ = PqKeys::register_pq_key(
		PqOrigin::signed(fix.who.clone()),
		bv_pk(&fix.pk_bytes),
		bv_sig(&sig),
		None,
	);
}

fuzz_target!(|data: &[u8]| {
	let fix = fixture();

	new_pq_ext().execute_with(|| {
		ensure_registered(fix);

		// A) Missing signature while key is registered.
		let _ = validate_ext(fix.who.clone(), None, &fix.base_call);

		// B) Truncated / garbage as Option<MlDsa65Signature>.
		let _ = MlDsa65Signature::try_from(data.to_vec());
		if data.len() >= ML_DSA_65_SIG_LEN {
			let mut arr = [0u8; ML_DSA_65_SIG_LEN];
			arr.copy_from_slice(&data[..ML_DSA_65_SIG_LEN]);
			let _ = validate_ext(fix.who.clone(), Some(bv_sig(&arr)), &fix.base_call);
		} else if let Ok(sig) = MlDsa65Signature::try_from(data.to_vec()) {
			let _ = validate_ext(fix.who.clone(), Some(sig), &fix.base_call);
		}

		// C) Replay against a different call (skip identical payload).
		if data != b"base" {
			let tweaked = remark_call(data.to_vec());
			let replay = validate_ext(fix.who.clone(), Some(bv_sig(&fix.base_sig)), &tweaked);
			assert!(
				replay.is_err(),
				"replayed PQ sig must not validate a different call"
			);
		}

		// D) Fresh valid sig — only every ~16th input to keep ML-DSA sign cost bounded.
		if data.first().copied().unwrap_or(0) & 0x0f == 0 {
			let call = remark_call(if data.is_empty() { b"x".to_vec() } else { data.to_vec() });
			let implication = TxBaseImplication(&call);
			let msg = extension_message(&ChainTag::get(), &implication);
			let good = fix.sk.try_sign(&msg, &[]).expect("sign");
			assert!(
				validate_ext(fix.who.clone(), Some(bv_sig(&good)), &call).is_ok(),
				"fresh valid PQ sig must accept"
			);
		}

		// E) Account without registered key: None is fine.
		let stranger = account(&pair("FuzzStranger"));
		let call = remark_call(b"s".to_vec());
		assert!(validate_ext(stranger, None, &call).is_ok());
	});
});
