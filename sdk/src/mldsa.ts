// ML-DSA-65 helpers (@noble/post-quantum ↔ runtime fips204). See docs/pq/MLDSA-SEED.md.
import { blake2b } from "@noble/hashes/blake2b";
import { ml_dsa65 } from "@noble/post-quantum/ml-dsa.js";
import { fromHex, toHex, type Hex } from "./proofs.js";

export const ML_DSA_SEED_PREFIX = "coali/mldsa-seed/v1";
export const ML_DSA_65_PK_LEN = 1952;
export const ML_DSA_65_SIG_LEN = 3309;
export const ML_DSA_65_SEED_LEN = 32;

const enc = new TextEncoder();

const concat = (...parts: Uint8Array[]): Uint8Array => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
};

/** seed32 = blake2_256("coali/mldsa-seed/v1" ‖ utf8(uri)) */
export function mldsaSeedFromUri(uri: string): Uint8Array {
  return blake2b(concat(enc.encode(ML_DSA_SEED_PREFIX), enc.encode(uri)), { dkLen: 32 });
}

export interface MlDsaKeypair {
  seed: Uint8Array;
  publicKey: Uint8Array;
  secretKey: Uint8Array;
}

/** Deterministic keypair from a full sr25519 URI string. */
export function mldsaKeypairFromUri(uri: string): MlDsaKeypair {
  const seed = mldsaSeedFromUri(uri);
  const { publicKey, secretKey } = ml_dsa65.keygen(seed);
  return { seed, publicKey, secretKey };
}

/** Keypair from a 32-byte seed (hex `0x…` or Uint8Array). */
export function mldsaKeypairFromSeed(seed: Uint8Array | string): MlDsaKeypair {
  const s = typeof seed === "string" ? fromHex(seed) : seed;
  if (s.length !== ML_DSA_65_SEED_LEN) throw new Error(`ML-DSA seed must be ${ML_DSA_65_SEED_LEN} bytes`);
  const { publicKey, secretKey } = ml_dsa65.keygen(s);
  return { seed: s, publicKey, secretKey };
}

export function mldsaSign(message: Uint8Array, secretKey: Uint8Array, opts: { deterministic?: boolean } = {}): Uint8Array {
  return ml_dsa65.sign(message, secretKey, opts.deterministic ? { extraEntropy: false } : undefined);
}

export function mldsaVerify(signature: Uint8Array, message: Uint8Array, publicKey: Uint8Array): boolean {
  if (signature.length !== ML_DSA_65_SIG_LEN || publicKey.length !== ML_DSA_65_PK_LEN) return false;
  try {
    return ml_dsa65.verify(signature, message, publicKey);
  } catch {
    return false;
  }
}

export const mldsaToHex = (bytes: Uint8Array): Hex => toHex(bytes);
