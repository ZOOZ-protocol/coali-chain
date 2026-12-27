// Identity v2 (runtime 217): KYC on a sub-address, no person code and no person country
// on chain. Live testnet is still 213: these helpers stay unused until 217 is on chain.
// Only the ZOOZ gateway computes the person code, off chain. This SDK never derives it.

import type { ApiPromise } from "@polkadot/api";

/* eslint-disable @typescript-eslint/no-explicit-any */

export type AppStatus = "Open" | "Approved" | "Suspended";
export type KybStatus = "None" | "Pending" | "Approved" | "Rejected";

export interface ChainKycAttestation {
  attestationId: number;
  level: number;
  over18: boolean;
  attester: string;
  attestedAt: number;
  expiresAt: number;
  certifiedZooz: boolean;
  appId: number | null;
}

export interface ChainApp {
  appId: number;
  owner: string;
  company: string;
  status: AppStatus;
  kyb: KybStatus;
  identityAttesterApproved: boolean;
  attester: string | null;
}

const q = (api: ApiPromise) => (api.query as any).identity;

/** ISO 3166-1 alpha-2, uppercase. Used for position countries. Tickets carry `countsAsNational`, not a person country. */
export function countryCode(country: string): string {
  const code = country.trim().toUpperCase();
  if (!/^[A-Z]{2}$/.test(code)) throw new Error("country must be ISO 3166-1 alpha-2");
  return code;
}

function asNumber(value: any): number {
  if (typeof value === "number") return value;
  if (typeof value === "bigint") return Number(value);
  if (value?.toNumber) return value.toNumber();
  return Number(value.toString());
}

function decodeAttestation(raw: any): ChainKycAttestation {
  return {
    attestationId: asNumber(raw.attestationId ?? raw.attestation_id),
    level: asNumber(raw.level),
    over18: Boolean(raw.over18?.isTrue ?? raw.over18 ?? raw.over_18),
    attester: raw.attester.toString(),
    attestedAt: asNumber(raw.attestedAt ?? raw.attested_at),
    expiresAt: asNumber(raw.expiresAt ?? raw.expires_at),
    certifiedZooz: Boolean(raw.certifiedZooz?.isTrue ?? raw.certifiedZooz ?? raw.certified_zooz),
    appId: optionAppId(raw.appId ?? raw.app_id),
  };
}

function optionAppId(value: any): number | null {
  if (value == null) return null;
  if (typeof value === "object" && "isSome" in value) {
    return value.isSome ? Number(value.unwrap().toString()) : null;
  }
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

async function liveCertified(
  api: ApiPromise,
  attester: string,
  appId: number | null,
  snapshot: boolean,
): Promise<boolean> {
  if (!snapshot) return false;
  const pot = (api.query as any).proofOfTrust;
  if (pot?.identityAttesters) {
    const gateway = await pot.identityAttesters(attester);
    if (gateway?.isSome) return true;
  }
  if (appId == null) return false;
  const app = await getApp(api, appId);
  return !!app && app.status === "Approved" && app.identityAttesterApproved && app.attester === attester;
}

/** All KYC attestations on one sub-address. Empty list if none. */
export async function getKycAttestations(
  api: ApiPromise,
  kycAddress: string,
): Promise<ChainKycAttestation[]> {
  const rec = await q(api).kycAttestations(kycAddress);
  const list = Array.isArray(rec) ? rec : (rec.toJSON?.() ?? []);
  const decoded = (list as unknown[]).map(decodeAttestation);
  const live = [];
  for (const row of decoded) {
    live.push({
      ...row,
      certifiedZooz: await liveCertified(api, row.attester, row.appId, row.certifiedZooz),
    });
  }
  return live;
}

/** App registry entry, or null. */
export async function getApp(api: ApiPromise, appId: number): Promise<ChainApp | null> {
  const rec = await q(api).apps(appId);
  if (rec.isNone) return null;
  const v = rec.unwrap();
  return {
    appId,
    owner: v.owner.toString(),
    company: new TextDecoder().decode(v.company.toU8a(true)),
    status: v.status.toString() as AppStatus,
    kyb: v.kyb.toString() as KybStatus,
    identityAttesterApproved: v.identityAttesterApproved.isTrue,
    attester: v.attester.isSome ? v.attester.unwrap().toString() : null,
  };
}

/** Call data only. The attester signs and pays. No country and no person code. */
export function attestKycCall(
  api: ApiPromise,
  kycAddress: string,
  level: number,
  over18: boolean,
  expiresAt: number,
) {
  if (!Number.isInteger(level) || level < 1 || level > 3) throw new Error("level must be 1, 2 or 3");
  if (!Number.isFinite(expiresAt) || expiresAt <= 0) throw new Error("expiresAt must be unix millis");
  return (api.tx as any).identity.attestKyc(kycAddress, level, over18, expiresAt);
}

export function revokeKycCall(api: ApiPromise, kycAddress: string, attestationId: number) {
  return (api.tx as any).identity.revokeKyc(kycAddress, attestationId);
}

/**
 * "Effacer mes données d'identité". The KYC sub-address holder signs.
 * The gateway erasure of the person code and country is off chain; this call
 * revokes every attestation on that KYC address. Old votes stay, unlinked.
 */
export function eraseKycCall(api: ApiPromise) {
  return (api.tx as any).identity.eraseKyc();
}

export function expireKycCall(api: ApiPromise, kycAddress: string, attestationId: number) {
  return (api.tx as any).identity.expireKyc(kycAddress, attestationId);
}

export function registerAppCall(api: ApiPromise, company: string) {
  return (api.tx as any).identity.registerApp(company);
}

export function setAppAttesterCall(
  api: ApiPromise,
  appId: number,
  attester: string,
  expiresAt: number,
  attesterSignature: string,
) {
  return (api.tx as any).identity.setAppAttester(appId, attester, expiresAt, attesterSignature);
}

export function closeAppCall(api: ApiPromise, appId: number) {
  return (api.tx as any).identity.closeApp(appId);
}

/** Totals stay split by gateway. Never add two gateways into one duplicate-free number. */
export function gatewayVoteTotals(
  rows: { gatewayId: number; name: string | null; votes: number; threeV: number }[],
) {
  return {
    byGateway: rows,
    duplicatesPossibleBetweenGateways: rows.length > 1,
  };
}

export function recordVoteByAppCall(
  api: ApiPromise,
  decisionId: string,
  voter: string,
  commitment: string,
  kind: string,
) {
  return (api.tx as any).coaliLedger.recordVoteByApp(decisionId, voter, commitment, kind);
}
