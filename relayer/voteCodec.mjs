// Bytes of a Coali vote. Must match the pallet vote_payload and the phone signer
// (israel3-app src/lib/zoozWallet/voteCodec.ts). Chain tag is the runtime default.
import { compactAddLength, hexToU8a, stringToU8a, u8aConcat } from "@polkadot/util";
import { blake2AsU8a } from "@polkadot/util-crypto";

export const CHAIN_TAG = "coali-01";
export const KIND_INDEX = { Direct: 0, Inferred: 1 };

export const uuidBytes = (uuid) => hexToU8a(`0x${String(uuid).replace(/-/g, "")}`);

export const commitmentOf = (decisionId, optionId, saltHex) =>
  blake2AsU8a(stringToU8a(`coali/commit/v1|${decisionId}|${optionId}|${saltHex}`));

export function votePayload(decisionId, voterPub, commitment, kind, chainTag = stringToU8a(CHAIN_TAG)) {
  const index = KIND_INDEX[kind];
  if (index === undefined) throw new Error(`unknown vote kind ${kind}`);
  return u8aConcat(
    compactAddLength(stringToU8a("coali/vote/v1")),
    chainTag,
    uuidBytes(decisionId),
    voterPub,
    commitment,
    new Uint8Array([index]),
  );
}
