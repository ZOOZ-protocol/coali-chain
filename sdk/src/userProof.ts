// Classic (v1) and Hybrid (v2) UserProof helpers for votes and trusts.
// Payload layouts match pallet-coali-ledger and relayer/voteCodec.mjs.
import { compactToU8a } from "@polkadot/util";
import { sr25519Verify } from "@polkadot/util-crypto";
import { Keyring } from "@polkadot/keyring";
import { blake2_256, decisionId, fromHex, toHex, type Hex } from "./proofs.js";
import { mldsaKeypairFromUri, mldsaSign, mldsaVerify } from "./mldsa.js";

export const CHAIN_TAG_DEFAULT = "coali-01";
export const KIND_INDEX = { Direct: 0, Inferred: 1 } as const;
export const ACTION_INDEX = { Give: 0, Revoke: 1 } as const;

export type VoteKind = keyof typeof KIND_INDEX;
export type TrustAction = keyof typeof ACTION_INDEX;
export type ProofKind = "Classic" | "Hybrid";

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

const compactBytes = (bytes: Uint8Array) => concat(compactToU8a(bytes.length), bytes);

const asBytes = (v: Uint8Array | string): Uint8Array => (typeof v === "string" ? fromHex(v) : v);

const asHex = (bytes: Uint8Array | string): Hex => (typeof bytes === "string" ? (bytes.startsWith("0x") ? (bytes as Hex) : (`0x${bytes}` as Hex)) : toHex(bytes));

const tagBytes = (chainTag: string | Uint8Array = CHAIN_TAG_DEFAULT): Uint8Array =>
  typeof chainTag === "string" ? enc.encode(chainTag) : chainTag;

const uuidBytes = (id: string): Uint8Array => fromHex(decisionId(id));

/** SCALE little-endian u32. */
export function encodeU32(n: number): Uint8Array {
  const u = new Uint8Array(4);
  new DataView(u.buffer).setUint32(0, n >>> 0, true);
  return u;
}

export function votePayloadV1(
  decision: string,
  voterPub: Uint8Array | string,
  commitment: Uint8Array | string,
  kind: VoteKind,
  chainTag: string | Uint8Array = CHAIN_TAG_DEFAULT,
): Uint8Array {
  const index = KIND_INDEX[kind];
  if (index === undefined) throw new Error(`unknown vote kind ${kind}`);
  return concat(
    compactBytes(enc.encode("coali/vote/v1")),
    tagBytes(chainTag),
    uuidBytes(decision),
    asBytes(voterPub),
    asBytes(commitment),
    new Uint8Array([index]),
  );
}

export function votePayloadV2(
  decision: string,
  voterPub: Uint8Array | string,
  commitment: Uint8Array | string,
  kind: VoteKind,
  mldsaPk: Uint8Array | string,
  chainTag: string | Uint8Array = CHAIN_TAG_DEFAULT,
): Uint8Array {
  const index = KIND_INDEX[kind];
  if (index === undefined) throw new Error(`unknown vote kind ${kind}`);
  return concat(
    compactBytes(enc.encode("coali/vote/v2")),
    tagBytes(chainTag),
    uuidBytes(decision),
    asBytes(voterPub),
    asBytes(commitment),
    new Uint8Array([index]),
    blake2_256(asBytes(mldsaPk)),
  );
}

export function trustPayloadV1(
  trusterPub: Uint8Array | string,
  trustedPub: Uint8Array | string,
  categoryId: number,
  action: TrustAction,
  nonce: number,
  chainTag: string | Uint8Array = CHAIN_TAG_DEFAULT,
): Uint8Array {
  return concat(
    compactBytes(enc.encode("coali/trust/v1")),
    tagBytes(chainTag),
    asBytes(trusterPub),
    asBytes(trustedPub),
    encodeU32(categoryId),
    new Uint8Array([ACTION_INDEX[action]]),
    encodeU32(nonce),
  );
}

export function trustPayloadV2(
  trusterPub: Uint8Array | string,
  trustedPub: Uint8Array | string,
  categoryId: number,
  action: TrustAction,
  nonce: number,
  mldsaPk: Uint8Array | string,
  chainTag: string | Uint8Array = CHAIN_TAG_DEFAULT,
): Uint8Array {
  return concat(
    compactBytes(enc.encode("coali/trust/v2")),
    tagBytes(chainTag),
    asBytes(trusterPub),
    asBytes(trustedPub),
    encodeU32(categoryId),
    new Uint8Array([ACTION_INDEX[action]]),
    encodeU32(nonce),
    blake2_256(asBytes(mldsaPk)),
  );
}

/** polkadot.js UserProof::Classic value. */
export function userProofClassic(sr25519Sig: Uint8Array | string) {
  return { Classic: { Sr25519: asHex(sr25519Sig) } };
}

/** polkadot.js UserProof::Hybrid value. */
export function userProofHybrid(sr25519Sig: Uint8Array | string, mldsaPk: Uint8Array | string, mldsaSig: Uint8Array | string) {
  return {
    Hybrid: {
      classic: { Sr25519: asHex(sr25519Sig) },
      mldsaPk: asHex(mldsaPk),
      mldsaSig: asHex(mldsaSig),
    },
  };
}

export type UserProofArg = ReturnType<typeof userProofClassic> | ReturnType<typeof userProofHybrid>;

export interface NormalizedProof {
  kind: ProofKind;
  classicBytes: Uint8Array;
  mldsaPk?: Uint8Array;
  mldsaSig?: Uint8Array;
}

/** Normalize a UserProof (polkadot.js / wallet / hex) into Classic | Hybrid bytes. */
export function normalizeUserProof(proof: unknown): NormalizedProof {
  if (typeof proof === "string") {
    return { kind: "Classic", classicBytes: fromHex(proof) };
  }
  if (!proof || typeof proof !== "object") throw new Error("unrecognized UserProof");
  const p = proof as Record<string, unknown>;

  if (p.Classic !== undefined || p.classic !== undefined) {
    const c = (p.Classic ?? p.classic) as Record<string, unknown> | string;
    const sig = typeof c === "string" ? c : ((c.Sr25519 ?? c.sr25519) as string);
    return { kind: "Classic", classicBytes: fromHex(sig) };
  }

  if (p.Hybrid !== undefined || p.hybrid !== undefined || p.mldsa_pk || p.mldsaPk) {
    const h = ((p.Hybrid ?? p.hybrid ?? p) as Record<string, unknown>);
    const classic = h.classic ?? h.sr25519 ?? h.Sr25519;
    const classicBytes =
      typeof classic === "string"
        ? fromHex(classic)
        : fromHex(String((classic as Record<string, unknown>).Sr25519 ?? (classic as Record<string, unknown>).sr25519));
    const mldsaPk = fromHex(String(h.mldsa_pk ?? h.mldsaPk));
    const mldsaSig = fromHex(String(h.mldsa_sig ?? h.mldsaSig));
    return { kind: "Hybrid", classicBytes, mldsaPk, mldsaSig };
  }

  throw new Error("unrecognized UserProof");
}

export interface VerifyProofResult {
  ok: boolean;
  kind: ProofKind;
}

export function verifyVoteProof(input: {
  proof: unknown;
  decision: string;
  voterPublicKey: Uint8Array | string;
  commitment: Uint8Array | string;
  kind: VoteKind;
  chainTag?: string | Uint8Array;
}): VerifyProofResult {
  const n = normalizeUserProof(input.proof);
  // @polkadot/util-crypto: sr25519Verify(message, signature, publicKey)
  if (n.kind === "Classic") {
    const payload = votePayloadV1(input.decision, input.voterPublicKey, input.commitment, input.kind, input.chainTag);
    return { ok: sr25519Verify(payload, n.classicBytes, asBytes(input.voterPublicKey)), kind: "Classic" };
  }
  const payload = votePayloadV2(input.decision, input.voterPublicKey, input.commitment, input.kind, n.mldsaPk!, input.chainTag);
  const classicOk = sr25519Verify(payload, n.classicBytes, asBytes(input.voterPublicKey));
  const pqOk = mldsaVerify(n.mldsaSig!, payload, n.mldsaPk!);
  return { ok: classicOk && pqOk, kind: "Hybrid" };
}

export function verifyTrustProof(input: {
  proof: unknown;
  trusterPublicKey: Uint8Array | string;
  trustedPublicKey: Uint8Array | string;
  categoryId: number;
  action: TrustAction;
  nonce: number;
  chainTag?: string | Uint8Array;
}): VerifyProofResult {
  const n = normalizeUserProof(input.proof);
  // @polkadot/util-crypto: sr25519Verify(message, signature, publicKey)
  if (n.kind === "Classic") {
    const payload = trustPayloadV1(
      input.trusterPublicKey,
      input.trustedPublicKey,
      input.categoryId,
      input.action,
      input.nonce,
      input.chainTag,
    );
    return { ok: sr25519Verify(payload, n.classicBytes, asBytes(input.trusterPublicKey)), kind: "Classic" };
  }
  const payload = trustPayloadV2(
    input.trusterPublicKey,
    input.trustedPublicKey,
    input.categoryId,
    input.action,
    input.nonce,
    n.mldsaPk!,
    input.chainTag,
  );
  const classicOk = sr25519Verify(payload, n.classicBytes, asBytes(input.trusterPublicKey));
  const pqOk = mldsaVerify(n.mldsaSig!, payload, n.mldsaPk!);
  return { ok: classicOk && pqOk, kind: "Hybrid" };
}

export interface HybridProofResult {
  proof: ReturnType<typeof userProofHybrid>;
  payload: Uint8Array;
  publicKey: Uint8Array;
  mldsaPublicKey: Uint8Array;
  kind: "Hybrid";
}

/**
 * Build a hybrid vote UserProof from an sr25519 URI (same derivation as the relayer / phone).
 * ML-DSA seed = blake2_256("coali/mldsa-seed/v1" ‖ utf8(uri)).
 */
export function createHybridVoteProof(input: {
  uri: string;
  decision: string;
  commitment: Uint8Array | string;
  kind: VoteKind;
  chainTag?: string | Uint8Array;
}): HybridProofResult {
  const pair = new Keyring({ type: "sr25519", ss58Format: 42 }).addFromUri(input.uri);
  const mldsa = mldsaKeypairFromUri(input.uri);
  const payload = votePayloadV2(input.decision, pair.publicKey, input.commitment, input.kind, mldsa.publicKey, input.chainTag);
  const classic = pair.sign(payload);
  const pq = mldsaSign(payload, mldsa.secretKey);
  return {
    proof: userProofHybrid(classic, mldsa.publicKey, pq),
    payload,
    publicKey: pair.publicKey,
    mldsaPublicKey: mldsa.publicKey,
    kind: "Hybrid",
  };
}

/**
 * Build a hybrid trust UserProof from an sr25519 URI.
 */
export function createHybridTrustProof(input: {
  uri: string;
  trustedPublicKey: Uint8Array | string;
  categoryId: number;
  action: TrustAction;
  nonce: number;
  chainTag?: string | Uint8Array;
}): HybridProofResult {
  const pair = new Keyring({ type: "sr25519", ss58Format: 42 }).addFromUri(input.uri);
  const mldsa = mldsaKeypairFromUri(input.uri);
  const payload = trustPayloadV2(
    pair.publicKey,
    input.trustedPublicKey,
    input.categoryId,
    input.action,
    input.nonce,
    mldsa.publicKey,
    input.chainTag,
  );
  const classic = pair.sign(payload);
  const pq = mldsaSign(payload, mldsa.secretKey);
  return {
    proof: userProofHybrid(classic, mldsa.publicKey, pq),
    payload,
    publicKey: pair.publicKey,
    mldsaPublicKey: mldsa.publicKey,
    kind: "Hybrid",
  };
}
