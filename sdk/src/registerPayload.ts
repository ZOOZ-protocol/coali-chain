// SCALE payload for pqKeys.registerPqKey — must match pallet_pq_keys::register_payload
// and relayer/registerPayload.mjs.
import { compactToU8a, hexToU8a } from "@polkadot/util";
import { decodeAddress } from "@polkadot/util-crypto";
import { blake2_256, fromHex, toHex, type Hex } from "./proofs.js";

export const REGISTER_CONTEXT = "coali/pq-register/v1";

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

/**
 * Bytes the new ML-DSA key signs on `register_pq_key`:
 * SCALE( b"coali/pq-register/v1", ChainTag[8], AccountId32, blake2_256(mldsa_pk) ).
 */
export function registerPayload(
  chainTag: Uint8Array | string,
  whoAddressOrPub: string | Uint8Array,
  mldsaPk: Uint8Array | string,
): Uint8Array {
  const tag = typeof chainTag === "string" ? (chainTag.startsWith("0x") ? fromHex(chainTag) : enc.encode(chainTag)) : chainTag;
  if (tag.length !== 8) throw new Error(`ChainTag must be 8 bytes (got ${tag.length})`);
  const who =
    typeof whoAddressOrPub === "string"
      ? decodeAddress(whoAddressOrPub)
      : whoAddressOrPub;
  if (who.length !== 32) throw new Error(`AccountId must be 32 bytes (got ${who.length})`);
  const pk = typeof mldsaPk === "string" ? fromHex(mldsaPk) : mldsaPk;
  return concat(compactBytes(enc.encode(REGISTER_CONTEXT)), tag, who, blake2_256(pk));
}

export function registerPayloadHex(
  chainTag: Uint8Array | string,
  whoAddressOrPub: string | Uint8Array,
  mldsaPk: Uint8Array | string,
): Hex {
  return toHex(registerPayload(chainTag, whoAddressOrPub, mldsaPk));
}

/** @internal re-export for callers that already use hex helpers */
export { hexToU8a };
