// ML-DSA-65 helpers for the Coali relayer (@noble/post-quantum ↔ runtime fips204).
// NIST context is always empty. See docs/pq/MLDSA-SEED.md.
import { stringToU8a, u8aConcat, u8aToHex, hexToU8a } from "@polkadot/util";
import { blake2AsU8a } from "@polkadot/util-crypto";
import { ml_dsa65 } from "@noble/post-quantum/ml-dsa.js";

export const ML_DSA_SEED_PREFIX = "coali/mldsa-seed/v1";
export const ML_DSA_65_PK_LEN = 1952;
export const ML_DSA_65_SIG_LEN = 3309;
export const ML_DSA_65_SEED_LEN = 32;

/** seed32 = blake2_256("coali/mldsa-seed/v1" ‖ utf8(uri)) */
export function mldsaSeedFromUri(uri) {
  return blake2AsU8a(u8aConcat(stringToU8a(ML_DSA_SEED_PREFIX), stringToU8a(uri)));
}

/** Deterministic keypair from a full sr25519 URI string. */
export function mldsaKeypairFromUri(uri) {
  const seed = mldsaSeedFromUri(uri);
  const { publicKey, secretKey } = ml_dsa65.keygen(seed);
  return { seed, publicKey, secretKey };
}

/** Keypair from a 32-byte seed (hex `0x…` or Uint8Array). */
export function mldsaKeypairFromSeed(seed) {
  const s = typeof seed === "string" ? hexToU8a(seed) : seed;
  if (s.length !== ML_DSA_65_SEED_LEN) throw new Error(`ML-DSA seed must be ${ML_DSA_65_SEED_LEN} bytes`);
  const { publicKey, secretKey } = ml_dsa65.keygen(s);
  return { seed: s, publicKey, secretKey };
}

export function mldsaSign(message, secretKey, { deterministic = false } = {}) {
  return ml_dsa65.sign(message, secretKey, deterministic ? { extraEntropy: false } : undefined);
}

export function mldsaVerify(signature, message, publicKey) {
  if (signature.length !== ML_DSA_65_SIG_LEN || publicKey.length !== ML_DSA_65_PK_LEN) return false;
  try {
    return ml_dsa65.verify(signature, message, publicKey);
  } catch {
    return false;
  }
}

export function parseSeedEnv(name, value) {
  if (value === undefined || value === "") return null;
  const hex = value.startsWith("0x") ? value : `0x${value}`;
  const bytes = hexToU8a(hex);
  if (bytes.length !== ML_DSA_65_SEED_LEN) {
    throw new Error(`${name} must be 32 bytes hex (got ${bytes.length})`);
  }
  return bytes;
}

export function toHex(u8a) {
  return u8aToHex(u8a);
}
