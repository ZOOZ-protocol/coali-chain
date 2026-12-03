// Bytes of a Coali vote / trust proof. Must match pallet-coali-ledger payloads
// and the phone signer (israel3-app src/lib/zoozWallet/voteCodec.ts).
import { compactAddLength, hexToU8a, stringToU8a, u8aConcat, u8aToHex, u8aToU8a } from "@polkadot/util";
import { blake2AsU8a } from "@polkadot/util-crypto";

/** Hex for polkadot.js Bytes args — raw Uint8Array is treated as already-SCALE-encoded. */
function asHex(bytes) {
  return typeof bytes === "string" ? bytes : u8aToHex(bytes);
}

export const CHAIN_TAG = "coali-01";
export const KIND_INDEX = { Direct: 0, Inferred: 1 };
export const ACTION_INDEX = { Give: 0, Revoke: 1 };

export const uuidBytes = (uuid) => hexToU8a(`0x${String(uuid).replace(/-/g, "")}`);

export const commitmentOf = (decisionId, optionId, saltHex) =>
  blake2AsU8a(stringToU8a(`coali/commit/v1|${decisionId}|${optionId}|${saltHex}`));

function tagBytes(chainTag) {
  return typeof chainTag === "string" ? stringToU8a(chainTag) : chainTag;
}

/** Classic vote payload (v1). */
export function votePayload(decisionId, voterPub, commitment, kind, chainTag = stringToU8a(CHAIN_TAG)) {
  const index = KIND_INDEX[kind];
  if (index === undefined) throw new Error(`unknown vote kind ${kind}`);
  return u8aConcat(
    compactAddLength(stringToU8a("coali/vote/v1")),
    tagBytes(chainTag),
    uuidBytes(decisionId),
    voterPub,
    commitment,
    new Uint8Array([index]),
  );
}

/**
 * Hybrid vote payload (v2). SCALE tuple matching pallet vote_payload_v2:
 * (b"coali/vote/v2", ChainTag, decision_id, voter, commitment, kind, blake2_256(mldsa_pk))
 */
export function votePayloadV2(decisionId, voterPub, commitment, kind, mldsaPk, chainTag = stringToU8a(CHAIN_TAG)) {
  const index = KIND_INDEX[kind];
  if (index === undefined) throw new Error(`unknown vote kind ${kind}`);
  // Compact-encoded BoundedVec-style context as SCALE bytes for &[u8] in a tuple:
  // the Rust side uses VOTE_CONTEXT_V2 as &[u8] which SCALE-encodes as compact-len + bytes.
  return u8aConcat(
    compactAddLength(stringToU8a("coali/vote/v2")),
    tagBytes(chainTag),
    uuidBytes(decisionId),
    u8aToU8a(voterPub),
    u8aToU8a(commitment),
    new Uint8Array([index]),
    blake2AsU8a(mldsaPk),
  );
}

/** Classic trust payload (v1). */
export function trustPayload(trusterPub, trustedPub, categoryId, action, nonce, chainTag, encodeU32) {
  return u8aConcat(
    compactAddLength(stringToU8a("coali/trust/v1")),
    tagBytes(chainTag),
    trusterPub,
    trustedPub,
    encodeU32(categoryId),
    new Uint8Array([ACTION_INDEX[action]]),
    encodeU32(nonce),
  );
}

/**
 * Hybrid trust payload (v2). SCALE tuple matching pallet trust_payload_v2.
 */
export function trustPayloadV2(trusterPub, trustedPub, categoryId, action, nonce, mldsaPk, chainTag, encodeU32) {
  return u8aConcat(
    compactAddLength(stringToU8a("coali/trust/v2")),
    tagBytes(chainTag),
    u8aToU8a(trusterPub),
    u8aToU8a(trustedPub),
    encodeU32(categoryId),
    new Uint8Array([ACTION_INDEX[action]]),
    encodeU32(nonce),
    blake2AsU8a(mldsaPk),
  );
}

/** Build a UserProof enum value for polkadot.js createType / extrinsic args. */
export function userProofClassic(sr25519SigBytes) {
  return { Classic: { Sr25519: asHex(sr25519SigBytes) } };
}

export function userProofHybrid(sr25519SigBytes, mldsaPk, mldsaSig) {
  return {
    Hybrid: {
      classic: { Sr25519: asHex(sr25519SigBytes) },
      mldsaPk: asHex(mldsaPk),
      mldsaSig: asHex(mldsaSig),
    },
  };
}

/**
 * Detect Classic vs Hybrid from a wallet outbox payload and return a normalized shape.
 * Classic: voter_signature = sr25519 hex (legacy).
 * Hybrid: voter_signature = { classic|sr25519, mldsa_pk, mldsa_sig } or parallel fields.
 */
export function parseWalletProof(payload) {
  const sig = payload.voter_signature;
  if (sig && typeof sig === "object" && (sig.mldsa_pk || sig.mldsaPk || sig.Hybrid)) {
    const hybrid = sig.Hybrid ?? sig;
    const classic = hybrid.classic ?? hybrid.sr25519 ?? hybrid.Sr25519;
    const mldsaPk = hexToU8a(hybrid.mldsa_pk ?? hybrid.mldsaPk);
    const mldsaSig = hexToU8a(hybrid.mldsa_sig ?? hybrid.mldsaSig);
    const classicBytes = typeof classic === "string" ? hexToU8a(classic) : hexToU8a(classic.Sr25519 ?? classic.sr25519);
    return { kind: "Hybrid", classicBytes, mldsaPk, mldsaSig };
  }
  if (payload.mldsa_pk && payload.mldsa_sig && payload.voter_signature) {
    return {
      kind: "Hybrid",
      classicBytes: hexToU8a(payload.voter_signature),
      mldsaPk: hexToU8a(payload.mldsa_pk),
      mldsaSig: hexToU8a(payload.mldsa_sig),
    };
  }
  if (typeof sig === "string") {
    return { kind: "Classic", classicBytes: hexToU8a(sig) };
  }
  throw new Error("unrecognized wallet vote signature format");
}
