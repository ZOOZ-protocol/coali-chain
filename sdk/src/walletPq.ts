// Durable ML-DSA-65 key for a user wallet (AccountPqKeys). Distinct from vote/trust ephemeral keys.
// See docs/pq/MLDSA-SEED.md § Wallet durable keys.
import type { ApiPromise } from "@polkadot/api";
import { Keyring } from "@polkadot/keyring";
import { encodeAddress } from "@polkadot/util-crypto";
import { fromHex, toHex, type Hex } from "./proofs.js";
import { mldsaKeypairFromUri, mldsaSign, mldsaVerify, type MlDsaKeypair } from "./mldsa.js";
import { registerPayload } from "./registerPayload.js";
import { CHAIN_TAG_DEFAULT } from "./userProof.js";

export const WALLET_PQ_PATH = "//coali//pq//wallet";
export const SS58_FORMAT = 42;

/**
 * Same normalisation as israel3-app `zoozWallet/keys.ts` `normalizeWords`.
 * Must stay identical or the durable ML-DSA key diverges between SDK and app.
 */
export const normalizeWords = (words: string): string => words.trim().toLowerCase().split(/\s+/).join(" ");

/** True when `secret` looks like a 32-byte hex seed (`0x` + 64 hex chars). */
export function isHexSeed(secret: string): boolean {
  return /^0x[0-9a-fA-F]{64}$/.test(secret.trim());
}

/**
 * URI used to derive the durable wallet ML-DSA key:
 * - mnemonic → `${normalizeWords(mnemonic)}//coali//pq//wallet`
 * - hex seed → `0x…//coali//pq//wallet`
 */
export function walletPqUri(mnemonicOrSeed: string): string {
  const raw = mnemonicOrSeed.trim();
  if (isHexSeed(raw)) return `${raw.toLowerCase()}${WALLET_PQ_PATH}`;
  return `${normalizeWords(raw)}${WALLET_PQ_PATH}`;
}

export function pairFromMnemonicOrSeed(mnemonicOrSeed: string) {
  const keyring = new Keyring({ type: "sr25519", ss58Format: SS58_FORMAT });
  const raw = mnemonicOrSeed.trim();
  if (isHexSeed(raw)) return keyring.addFromUri(raw.toLowerCase());
  return keyring.addFromUri(normalizeWords(raw));
}

export interface CreatePqRegistrationInput {
  /** BIP39 mnemonic (any casing/spacing — normalised like Israel 3) or `0x` + 64 hex. */
  mnemonicOrSeed: string;
  /** 8-byte chain tag (`"coali-01"` or Uint8Array). */
  chainTag?: string | Uint8Array;
  /** Expected SS58 address; must equal the address derived from mnemonicOrSeed. */
  account: string;
}

export interface CreatePqRegistrationResult {
  /** URI string hashed for the ML-DSA seed (after normalisation). */
  uri: string;
  address: string;
  mldsa: MlDsaKeypair;
  /** SCALE payload signed by the new ML-DSA key. */
  payload: Uint8Array;
  /** Hex public key for `pqKeys.registerPqKey`. */
  mldsaPk: Hex;
  /** Hex signature for `pqKeys.registerPqKey`. */
  mldsaSig: Hex;
  /** Always null — first registration only (no rotation in 0.5.1). */
  oldMldsaSig: null;
  /**
   * Args for `api.tx.pqKeys.registerPqKey(...)`.
   * Submit with CheckPqSignature = None (key not registered yet).
   */
  registerArgs: [Hex, Hex, null];
}

/**
 * Build a first-time `pqKeys.registerPqKey` proof for a user wallet.
 * Does not submit the extrinsic. After success on chain, every extrinsic from
 * this account must use `signWithOptionalPq` with the same durable ML-DSA key.
 */
export function createPqRegistration(input: CreatePqRegistrationInput): CreatePqRegistrationResult {
  const uri = walletPqUri(input.mnemonicOrSeed);
  const pair = pairFromMnemonicOrSeed(input.mnemonicOrSeed);
  const address = encodeAddress(pair.publicKey, SS58_FORMAT);
  const expected = encodeAddress(input.account, SS58_FORMAT);
  if (address !== expected) {
    throw new Error(
      `account mismatch: mnemonic/seed derives ${address}, but account was ${expected}`,
    );
  }

  const chainTag = input.chainTag ?? CHAIN_TAG_DEFAULT;
  const mldsa = mldsaKeypairFromUri(uri);
  const payload = registerPayload(chainTag, address, mldsa.publicKey);
  const sig = mldsaSign(payload, mldsa.secretKey);
  if (!mldsaVerify(sig, payload, mldsa.publicKey)) {
    throw new Error("internal: ML-DSA registration signature does not verify");
  }
  const mldsaSig = toHex(sig);
  const mldsaPk = toHex(mldsa.publicKey);

  return {
    uri,
    address,
    mldsa,
    payload,
    mldsaPk,
    mldsaSig,
    oldMldsaSig: null,
    registerArgs: [mldsaPk, mldsaSig, null],
  };
}

/** Durable ML-DSA keypair for a wallet (same derivation as `createPqRegistration`). */
export function walletMlDsaKeypair(mnemonicOrSeed: string): MlDsaKeypair {
  return mldsaKeypairFromUri(walletPqUri(mnemonicOrSeed));
}

/**
 * Read `AccountPqKeys` for an address. Returns the registered public key bytes, or null.
 */
export async function getPqKey(api: ApiPromise, address: string): Promise<Uint8Array | null> {
  const q = (api.query as {
    pqKeys?: { accountPqKeys: (a: string) => Promise<{ isSome: boolean; unwrap: () => { toU8a: (bare?: boolean) => Uint8Array } }> };
  }).pqKeys;
  if (!q?.accountPqKeys) return null;
  const v = await q.accountPqKeys(address);
  if (!v.isSome) return null;
  // BoundedVec: toU8a(true) = bare bytes without length prefix.
  return v.unwrap().toU8a(true);
}

/** True when on-chain PQ public key equals the key derived from mnemonicOrSeed. */
export async function pqKeyMatchesWallet(
  api: ApiPromise,
  address: string,
  mnemonicOrSeed: string,
): Promise<boolean> {
  const onChain = await getPqKey(api, address);
  if (!onChain) return false;
  const local = walletMlDsaKeypair(mnemonicOrSeed).publicKey;
  if (onChain.length !== local.length) return false;
  for (let i = 0; i < onChain.length; i++) if (onChain[i] !== local[i]) return false;
  return true;
}

export { fromHex };
