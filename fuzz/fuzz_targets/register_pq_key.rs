//! Fuzz `pallet_pq_keys::register_pq_key` with malformed pk / sig sizes and bytes.
#![no_main]

use coali_fuzz::{account, new_pq_ext, pair, PqKeys, PqOrigin};
use libfuzzer_sys::fuzz_target;
use pallet_pq_keys::{MlDsa65Public, MlDsa65Signature, ML_DSA_65_PK_LEN, ML_DSA_65_SIG_LEN};

fn take_bv_pk(bytes: &[u8]) -> Option<MlDsa65Public> {
	MlDsa65Public::try_from(bytes.to_vec()).ok()
}

fn take_bv_sig(bytes: &[u8]) -> Option<MlDsa65Signature> {
	MlDsa65Signature::try_from(bytes.to_vec()).ok()
}

fuzz_target!(|data: &[u8]| {
	new_pq_ext().execute_with(|| {
		let who = account(&pair("FuzzAlice"));
		let origin = PqOrigin::signed(who);

		// Variable-length slices: most fail BoundedVec::try_from (wrong len) — must not panic.
		let split = if data.is_empty() { 0 } else { (data[0] as usize % 64) + 1 };
		let body = if data.len() > 1 { &data[1..] } else { &[][..] };
		let (a, b) = body.split_at(split.min(body.len()));
		let (c, d) = b.split_at((b.len() / 2).min(b.len()));

		for pk_bytes in [a, body, &body[..body.len().min(ML_DSA_65_PK_LEN)], &[0u8; 0][..]] {
			let Some(pk) = take_bv_pk(pk_bytes) else { continue };
			for sig_bytes in [c, d, body, &body[..body.len().min(ML_DSA_65_SIG_LEN)]] {
				let Some(sig) = take_bv_sig(sig_bytes) else { continue };
				// First registration: old_mldsa_sig = None (Some with garbage also exercised).
				let _ = PqKeys::register_pq_key(origin.clone(), pk.clone(), sig.clone(), None);
				if let Some(old) = take_bv_sig(d) {
					let _ = PqKeys::register_pq_key(origin.clone(), pk.clone(), sig, Some(old));
				}
			}
		}

		// Exact-size garbage (always constructs BoundedVec) — verify rejects, no panic.
		if body.len() >= ML_DSA_65_PK_LEN + ML_DSA_65_SIG_LEN {
			let pk = take_bv_pk(&body[..ML_DSA_65_PK_LEN]).expect("len");
			let sig = take_bv_sig(&body[ML_DSA_65_PK_LEN..ML_DSA_65_PK_LEN + ML_DSA_65_SIG_LEN])
				.expect("len");
			let _ = PqKeys::register_pq_key(origin, pk, sig, None);
		}
	});
});
