//! Isolated ML-DSA-65 (FIPS 204) proof-of-concept for the runtime.
//!
//! Gated by feature `pq-poc`. Not used by coali-ledger, not deployed.
//! Purpose: confirm `fips204` links into Substrate WASM and that verify works.

use fips204::ml_dsa_65::{self, PK_LEN, SIG_LEN};
use fips204::traits::{SerDes, Verifier};

/// ML-DSA-65 public key size (bytes).
pub const ML_DSA_65_PK_LEN: usize = PK_LEN;
/// ML-DSA-65 signature size (bytes).
pub const ML_DSA_65_SIG_LEN: usize = SIG_LEN;

/// Verify an ML-DSA-65 signature over `message` with empty NIST context.
///
/// Returns `false` if the public key is malformed or the signature does not verify.
#[inline(never)]
pub fn verify_ml_dsa_65(pk_bytes: &[u8; PK_LEN], sig: &[u8; SIG_LEN], message: &[u8]) -> bool {
	let Ok(pk) = ml_dsa_65::PublicKey::try_from_bytes(*pk_bytes) else {
		return false;
	};
	pk.verify(message, sig, &[])
}

/// Keep the verifier in the WASM binary when this feature is enabled (avoids LTO strip).
#[used]
static PQ_POC_KEEP: fn(&[u8; PK_LEN], &[u8; SIG_LEN], &[u8]) -> bool = verify_ml_dsa_65;

#[cfg(test)]
mod tests {
	use super::*;
	use fips204::traits::Signer;
	use std::time::Instant;

	fn sample_signed() -> ([u8; PK_LEN], [u8; SIG_LEN], [u8; 32]) {
		let message = [7u8; 32];
		let (pk, sk) = ml_dsa_65::try_keygen().expect("keygen");
		let sig = sk.try_sign(&message, &[]).expect("sign");
		(pk.into_bytes(), sig, message)
	}

	#[test]
	fn ml_dsa_65_sizes() {
		assert_eq!(ML_DSA_65_PK_LEN, 1952);
		assert_eq!(ML_DSA_65_SIG_LEN, 3309);
	}

	#[test]
	fn ml_dsa_65_accepts_valid_signature() {
		let (pk, sig, message) = sample_signed();
		assert!(verify_ml_dsa_65(&pk, &sig, &message));
	}

	#[test]
	fn ml_dsa_65_rejects_tampered_signature() {
		let (pk, mut sig, message) = sample_signed();
		sig[0] ^= 0x01;
		assert!(!verify_ml_dsa_65(&pk, &sig, &message));
	}

	#[test]
	fn ml_dsa_65_rejects_tampered_message() {
		let (pk, sig, mut message) = sample_signed();
		message[0] ^= 0x01;
		assert!(!verify_ml_dsa_65(&pk, &sig, &message));
	}

	#[test]
	fn ml_dsa_65_rejects_wrong_key() {
		let (_pk1, sig, message) = sample_signed();
		let (pk2, _sk2) = ml_dsa_65::try_keygen().expect("keygen2");
		assert!(!verify_ml_dsa_65(&pk2.into_bytes(), &sig, &message));
	}

	#[test]
	fn ml_dsa_65_rejects_malformed_public_key() {
		let (_pk, sig, message) = sample_signed();
		let bad_pk = [0u8; PK_LEN];
		assert!(!verify_ml_dsa_65(&bad_pk, &sig, &message));
	}

	/// Native timing sample used for the PoC report (not a formal benchmark).
	#[test]
	fn ml_dsa_65_verify_timing_native() {
		let (pk, sig, message) = sample_signed();
		assert!(verify_ml_dsa_65(&pk, &sig, &message));

		let warmup = 5;
		for _ in 0..warmup {
			core::hint::black_box(verify_ml_dsa_65(&pk, &sig, &message));
		}

		let iterations = 50u32;
		let start = Instant::now();
		for _ in 0..iterations {
			core::hint::black_box(verify_ml_dsa_65(&pk, &sig, &message));
		}
		let elapsed = start.elapsed();
		let avg_us = elapsed.as_micros() as f64 / iterations as f64;
		eprintln!(
			"pq-poc native ML-DSA-65 verify: {iterations} iters in {:?} (avg {avg_us:.1} µs)",
			elapsed
		);
		// Sanity: should finish well under a second on CI/dev machines.
		assert!(elapsed.as_secs() < 30, "verify unexpectedly slow: {elapsed:?}");
	}
}
