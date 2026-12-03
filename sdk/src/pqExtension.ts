// CheckPqSignature helpers for runtime 211 TxExtension.
// Same message and ExtDef as relayer/pqExtension.mjs.
import type { ApiPromise, SubmittableResult } from "@polkadot/api";
import type { SubmittableExtrinsic } from "@polkadot/api/types";
import type { IKeyringPair } from "@polkadot/types/types";
import { compactToU8a, u8aEq, u8aToHex, hexToU8a } from "@polkadot/util";
import { blake2_256, fromHex, type Hex } from "./proofs.js";
import { mldsaSign, type MlDsaKeypair } from "./mldsa.js";

export const PQ_EXT_VERSION = 0;

/** ExtDef for ApiPromise.create({ signedExtensions }) / setSignedExtensions. */
export const CHECK_PQ_SIGNED_EXTENSIONS = {
  AuthorizeCall: { extrinsic: {}, payload: {} },
  CheckPqSignature: {
    extrinsic: { mldsaSig: "Option<Bytes>" },
    payload: {},
  },
} as const;

type ApiWithFlag = ApiPromise & { __pqExtRegistered?: boolean };

/** Teach polkadot.js how to SCALE-encode CheckPqSignature. */
export function ensurePqExtensionRegistered(api: ApiPromise): void {
  const a = api as ApiWithFlag;
  if (a.__pqExtRegistered) return;
  api.registry.setSignedExtensions(api.registry.signedExtensions, {
    ...CHECK_PQ_SIGNED_EXTENSIONS,
  });
  a.__pqExtRegistered = true;
}

export interface PqImplicationParts {
  callU8a: Uint8Array;
  eraU8a: Uint8Array;
  nonce: number;
  tip?: bigint | number;
  metadataMode?: number;
  genesisHash: Uint8Array | string;
  blockHash: Uint8Array | string;
  metadataHash?: Uint8Array | string | null;
  extensionVersion?: number;
}

const concat = (...parts: Uint8Array[]): Uint8Array => {
  const out = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
};

const asU8a = (v: Uint8Array | string): Uint8Array => (typeof v === "string" ? fromHex(v) : v);

/**
 * Message ML-DSA signs for CheckPqSignature:
 * blake2_256( ChainTag[8] ‖ ImplicationParts ).
 */
export function pqExtensionMessage(chainTag: Uint8Array, parts: PqImplicationParts): Uint8Array {
  if (chainTag.length !== 8) throw new Error("ChainTag must be 8 bytes");
  const tip = BigInt(parts.tip ?? 0);
  const metaImplicit =
    parts.metadataHash == null
      ? new Uint8Array([0])
      : concat(new Uint8Array([1]), asU8a(parts.metadataHash));
  const implication = concat(
    new Uint8Array([(parts.extensionVersion ?? PQ_EXT_VERSION) & 0xff]),
    parts.callU8a,
    parts.eraU8a,
    compactToU8a(parts.nonce),
    compactToU8a(tip),
    new Uint8Array([(parts.metadataMode ?? 0) & 0xff]),
    asU8a(parts.genesisHash),
    asU8a(parts.blockHash),
    metaImplicit,
  );
  return blake2_256(concat(chainTag, implication));
}

export interface SignWithOptionalPqResult {
  signed: SubmittableExtrinsic<"promise", SubmittableResult>;
  mldsaSig: Uint8Array | null;
}

/**
 * Sign an extrinsic with optional CheckPqSignature.
 * Pass `mldsa: null` to leave the extension as None (pre-register behaviour).
 */
export async function signWithOptionalPq(
  api: ApiPromise,
  tx: SubmittableExtrinsic<"promise", SubmittableResult>,
  pair: IKeyringPair,
  opts: {
    nonce: number;
    tip?: bigint | number;
    mldsa?: MlDsaKeypair | null;
    chainTag: Uint8Array;
    immortal?: boolean;
  },
): Promise<SignWithOptionalPqResult> {
  ensurePqExtensionRegistered(api);
  const genesisHash = api.genesisHash;
  let era;
  let blockHash;
  if (opts.immortal) {
    era = api.registry.createType("ExtrinsicEra", "Immortal");
    blockHash = genesisHash;
  } else {
    const header = await api.rpc.chain.getHeader();
    era = api.registry.createType("ExtrinsicEra", {
      current: header.number.toNumber(),
      period: 64,
    });
    blockHash = header.hash;
  }

  const tipN = BigInt(opts.tip ?? 0);
  let mldsaSigOpt: Uint8Array | null = null;
  if (opts.mldsa) {
    const msg = pqExtensionMessage(opts.chainTag, {
      callU8a: tx.method.toU8a(),
      eraU8a: era.toU8a(),
      nonce: opts.nonce,
      tip: tipN,
      metadataMode: 0,
      genesisHash,
      blockHash,
    });
    mldsaSigOpt = mldsaSign(msg, opts.mldsa.secretKey);
  }

  // mldsaSig is a custom CheckPqSignature field (runtime 211); not in stock SignerOptions typings.
  const signed = await tx.signAsync(pair, {
    nonce: opts.nonce,
    tip: tipN,
    era,
    blockHash,
    genesisHash,
    mldsaSig: mldsaSigOpt ? u8aToHex(mldsaSigOpt) : null,
  } as Parameters<typeof tx.signAsync>[1]);

  return { signed, mldsaSig: mldsaSigOpt };
}

/** True if AccountPqKeys has an entry for this address. */
export async function hasRegisteredPqKey(api: ApiPromise, address: string): Promise<boolean> {
  const q = (api.query as { pqKeys?: { accountPqKeys: (a: string) => Promise<{ isSome: boolean }> } }).pqKeys;
  if (!q?.accountPqKeys) return false;
  const v = await q.accountPqKeys(address);
  return v.isSome;
}

export function assertCallChangesBreakPq(
  chainTag: Uint8Array,
  parts: PqImplicationParts,
  sig: Uint8Array,
  publicKey: Uint8Array,
  verify: (signature: Uint8Array, message: Uint8Array, publicKey: Uint8Array) => boolean,
): void {
  const good = pqExtensionMessage(chainTag, parts);
  if (!verify(sig, good, publicKey)) throw new Error("PQ sig does not verify on original call");
  const tweaked = parts.callU8a.slice();
  tweaked[tweaked.length - 1]! ^= 0x01;
  const bad = pqExtensionMessage(chainTag, { ...parts, callU8a: tweaked });
  if (u8aEq(good, bad)) throw new Error("tweaked call produced same PQ message");
  if (verify(sig, bad, publicKey)) throw new Error("PQ sig still verifies after call tweak");
}

/** Hex helper re-export for callers that already hold Uint8Array tags. */
export const chainTagHex = (tag: Uint8Array): Hex => `0x${[...tag].map((b) => b.toString(16).padStart(2, "0")).join("")}` as Hex;

export { hexToU8a };
