//! Fuzz `verify_ml_dsa_65` with malformed keys, signatures and messages.
#![no_main]

use libfuzzer_sys::fuzz_target;
use pallet_coali_ledger::{verify_ml_dsa_65, ML_DSA_65_PK_LEN, ML_DSA_65_SIG_LEN};
use pallet_pq_keys::verify_ml_dsa_65 as verify_pq;

fuzz_target!(|data: &[u8]| {
	// Split input into pk | sig | message with variable offsets so lengths
	// are often wrong (truncation / padding) — the API takes fixed arrays.
	let n = data.len();
	let mut pk = [0u8; ML_DSA_65_PK_LEN];
	let mut sig = [0u8; ML_DSA_65_SIG_LEN];

	if n > 0 {
		let pk_take = (data[0] as usize % (ML_DSA_65_PK_LEN + 8)).min(n.saturating_sub(1));
		let rest = &data[1..];
		let copy_pk = pk_take.min(rest.len()).min(ML_DSA_65_PK_LEN);
		pk[..copy_pk].copy_from_slice(&rest[..copy_pk]);

		let after_pk = &rest[copy_pk.min(rest.len())..];
		let sig_hint = after_pk.first().copied().unwrap_or(0) as usize;
		let sig_take = (sig_hint % (ML_DSA_65_SIG_LEN + 8)).min(after_pk.len().saturating_sub(1));
		let after_hint = if after_pk.is_empty() { after_pk } else { &after_pk[1..] };
		let copy_sig = sig_take.min(after_hint.len()).min(ML_DSA_65_SIG_LEN);
		sig[..copy_sig].copy_from_slice(&after_hint[..copy_sig]);
		let message = &after_hint[copy_sig.min(after_hint.len())..];

		// Must not panic; return value is unconstrained for garbage.
		let a = verify_ml_dsa_65(&pk, &sig, message);
		let b = verify_pq(&pk, &sig, message);
		// Both crates wrap the same fips204 path — results must agree.
		assert_eq!(a, b, "ledger vs pq-keys verify disagree");
	}

	// All-zero and all-0xff keys (known malformed / weak).
	let zpk = [0u8; ML_DSA_65_PK_LEN];
	let zsig = [0u8; ML_DSA_65_SIG_LEN];
	let fpk = [0xffu8; ML_DSA_65_PK_LEN];
	let fsig = [0xffu8; ML_DSA_65_SIG_LEN];
	let _ = verify_ml_dsa_65(&zpk, &zsig, data);
	let _ = verify_ml_dsa_65(&fpk, &fsig, data);
	let _ = verify_ml_dsa_65(&zpk, &fsig, b"");
	let _ = verify_ml_dsa_65(&fpk, &zsig, b"coali/pq-fuzz");
});
