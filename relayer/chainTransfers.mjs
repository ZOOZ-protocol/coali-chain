/** Ops-wallet queue (chain_transfer_requests). Amounts are whole ZOOZ. */

export const CHAIN_TRANSFER_MAX = 1000n;
export const ZOOZ_UNIT = 1_000_000_000n;
export const OVER_CAP_ERROR = "above 1000 ZOOZ without super_admin approval";

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

/** Off unless this process is the Israel 3 testnet relayer and the flag is exactly "true". */
export function chainTransfersEnabled({ flag, network, welcomeReady }) {
  return flag === "true" && network !== "mainnet" && welcomeReady === true;
}

export function isRequestId(id) {
  return typeof id === "string" && UUID.test(id);
}

/** Whole ZOOZ from a PostgREST numeric (number or digit string). Null when it is not a safe positive integer. */
export function wholeZooz(amount) {
  if (typeof amount === "bigint") return amount > 0n ? amount : null;
  if (typeof amount === "number") {
    if (!Number.isSafeInteger(amount) || amount <= 0) return null;
    return BigInt(amount);
  }
  if (typeof amount === "string" && /^[1-9]\d*$/.test(amount)) {
    try { return BigInt(amount); }
    catch { return null; }
  }
  return null;
}

/**
 * What to do with one queue row.
 * A row already 'sent' is never submitted again.
 * Above 1000 ZOOZ, only a super_admin approval sends. 1000 itself still sends.
 */
export function queueAction(row) {
  if (row?.status === "sent") return { action: "alert" };
  if (row?.status !== "pending") return { action: "skip" };
  const amount = wholeZooz(row.amount);
  if (amount === null) return { action: "fail", error: "invalid amount" };
  if (amount > CHAIN_TRANSFER_MAX && row.super_admin_approved !== true) {
    return { action: "fail", error: OVER_CAP_ERROR };
  }
  return { action: "send", planck: (amount * ZOOZ_UNIT).toString() };
}

/** The pending → sent update matched this row and no other. */
export function claimed(updated) {
  return Array.isArray(updated) && updated.length === 1;
}

/** True the first time this sent row is seen. Later ticks stay quiet. */
export function rememberSentAlert(id, seen) {
  if (seen.has(id)) return false;
  seen.add(id);
  return true;
}
