// CheckPqSignature helper: build the ML-DSA message the runtime verifies and
// attach Option<MlDsaSig> when signing extrinsics (polkadot.js).
//
// Runtime TxExtension order (coali 211):
//   AuthorizeCall, CheckNonZeroSender, CheckSpecVersion, CheckTxVersion,
//   CheckPqSignature,          ← signs implication of everything AFTER it
//   CheckGenesis, CheckEra, CheckNonce, CheckWeight,
//   ChargeTransactionPayment, CheckMetadataHash, WeightReclaim
//
// Message = blake2_256( SCALE( ChainTag[8], ImplicationParts ) )
// ImplicationParts (flat SCALE) =
//   u8(extVersion=0) || call
//   || Era || Compact(nonce) || Compact(tip) || mode(u8)
//   || genesisHash || eraBirthHash || Option(metadataHash)
// See pallet-pq-keys::extension_message + docs/pq/DEPLOY-ORDER.md.
import { compactToU8a, u8aConcat, u8aEq, hexToU8a, u8aToHex } from "@polkadot/util";
import { blake2AsU8a } from "@polkadot/util-crypto";

export const PQ_EXT_VERSION = 0;

/** ExtDef for ApiPromise.create({ signedExtensions }) / setSignedExtensions userExtensions. */
export const CHECK_PQ_SIGNED_EXTENSIONS = {
  // Empty extrinsic data — same as treating unknown as no-effect, but silences the warning.
  AuthorizeCall: { extrinsic: {}, payload: {} },
  CheckPqSignature: {
    // SCALE matches Option<BoundedVec<u8, 3309>> for valid lengths.
    extrinsic: {
      mldsaSig: "Option<Bytes>",
    },
    payload: {},
  },
};

/** Teach polkadot.js how to SCALE-encode CheckPqSignature (Option of ML-DSA sig bytes). */
export function ensurePqExtensionRegistered(api) {
  if (api.__pqExtRegistered) return;
  // Identifier must match TransactionExtension::IDENTIFIER / metadata.
  // Unknown extensions are otherwise omitted → codec panic on the node.
  api.registry.setSignedExtensions(api.registry.signedExtensions, {
    ...(api.registry._userExtensions || {}),
    ...CHECK_PQ_SIGNED_EXTENSIONS,
  });
  api.__pqExtRegistered = true;
}

/**
 * Build the bytes that ML-DSA signs (already blake2-hashed message = 32 bytes).
 * @param {Uint8Array} chainTag 8 bytes
 * @param {object} parts
 */
export function pqExtensionMessage(chainTag, parts) {
  if (chainTag.length !== 8) throw new Error("ChainTag must be 8 bytes");
  const {
    callU8a,
    eraU8a,
    nonce,
    tip = 0n,
    metadataMode = 0,
    genesisHash,
    blockHash,
    metadataHash = null,
    extensionVersion = PQ_EXT_VERSION,
  } = parts;

  const tipU8a = compactToU8a(typeof tip === "bigint" ? tip : BigInt(tip));
  const nonceU8a = compactToU8a(nonce);
  const modeU8a = new Uint8Array([metadataMode & 0xff]);
  const metaImplicit =
    metadataHash == null
      ? new Uint8Array([0])
      : u8aConcat(new Uint8Array([1]), metadataHash instanceof Uint8Array ? metadataHash : hexToU8a(metadataHash));

  // ImplicationParts.encode() with empty PhantomData extensions omitted.
  const implication = u8aConcat(
    new Uint8Array([extensionVersion]),
    callU8a,
    eraU8a,
    nonceU8a,
    tipU8a,
    modeU8a,
    genesisHash instanceof Uint8Array ? genesisHash : hexToU8a(genesisHash),
    blockHash instanceof Uint8Array ? blockHash : hexToU8a(blockHash),
    metaImplicit,
  );

  // SCALE (ChainTag, implication_as_Encode) — Implication is Encode via nested
  // parts, which flatten to `implication` above; outer tuple prefixes ChainTag.
  return blake2AsU8a(u8aConcat(chainTag, implication));
}

/**
 * Sign an extrinsic with optional CheckPqSignature.
 * If `mldsa` is null, leaves CheckPqSignature = None (pre-register behaviour).
 */
export async function signWithOptionalPq(api, tx, pair, { nonce, tip = 0, mldsa = null, chainTag, immortal = false }) {
  ensurePqExtensionRegistered(api);
  const genesisHash = api.genesisHash;
  let era;
  let blockHash;
  if (immortal) {
    era = api.registry.createType("ExtrinsicEra", "Immortal");
    blockHash = genesisHash;
  } else {
    const header = await api.rpc.chain.getHeader();
    const period = 64;
    era = api.registry.createType("ExtrinsicEra", {
      current: header.number.toNumber(),
      period,
    });
    blockHash = header.hash;
  }

  const callU8a = tx.method.toU8a();
  const tipN = BigInt(tip);

  let mldsaSigOpt = null;
  if (mldsa) {
    const msg = pqExtensionMessage(chainTag, {
      callU8a,
      eraU8a: era.toU8a(),
      nonce,
      tip: tipN,
      metadataMode: 0,
      genesisHash,
      blockHash,
    });
    const { mldsaSign } = await import("./mlDsa.mjs");
    mldsaSigOpt = mldsaSign(msg, mldsa.secretKey);
  }

  // Option<Bytes>: omit / null → None (0x00). Some → full sig bytes.
  const signed = await tx.signAsync(pair, {
    nonce,
    tip: tipN,
    era,
    blockHash,
    genesisHash,
    mldsaSig: mldsaSigOpt ? u8aToHex(mldsaSigOpt) : null,
  });

  return { signed, mldsaSig: mldsaSigOpt };
}

/** True if AccountPqKeys has an entry for this address. */
export async function hasRegisteredPqKey(api, address) {
  if (!api.query.pqKeys?.accountPqKeys) return false;
  const v = await api.query.pqKeys.accountPqKeys(address);
  return v.isSome;
}

export function assertCallChangesBreakPq(chainTag, parts, sig, publicKey, mldsaVerify) {
  const good = pqExtensionMessage(chainTag, parts);
  if (!mldsaVerify(sig, good, publicKey)) throw new Error("PQ sig does not verify on original call");
  const tweaked = parts.callU8a.slice();
  tweaked[tweaked.length - 1] ^= 0x01;
  const bad = pqExtensionMessage(chainTag, { ...parts, callU8a: tweaked });
  if (u8aEq(good, bad)) throw new Error("tweaked call produced same PQ message");
  if (mldsaVerify(sig, bad, publicKey)) throw new Error("PQ sig still verifies after call tweak");
}
