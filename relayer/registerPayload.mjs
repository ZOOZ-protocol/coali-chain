// SCALE payload for pqKeys.registerPqKey — must match pallet_pq_keys::register_payload.
import { compactAddLength, stringToU8a, u8aConcat } from "@polkadot/util";
import { blake2AsU8a, decodeAddress } from "@polkadot/util-crypto";

export const REGISTER_CONTEXT = "coali/pq-register/v1";

export function registerPayload(chainTag, whoAddressOrPub, mldsaPk) {
  const who =
    typeof whoAddressOrPub === "string"
      ? decodeAddress(whoAddressOrPub)
      : whoAddressOrPub;
  return u8aConcat(
    compactAddLength(stringToU8a(REGISTER_CONTEXT)),
    chainTag,
    who,
    blake2AsU8a(mldsaPk),
  );
}
