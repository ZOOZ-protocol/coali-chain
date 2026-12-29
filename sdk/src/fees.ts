// Fee quotes for runtime 218: three KYC levels, ZOOZ and dollars.
import type { ApiPromise } from "@polkadot/api";

const UNIT = 1_000_000_000n;

export interface FeeSchedule {
  priceUsd: number;
  level1Usd: number;
  level2Usd: number;
  level3Usd: number;
  level1Zooz: string;
  level2Zooz: string;
  level3Zooz: string;
}

function zoozFor(microUsd: bigint, priceMicro: bigint): bigint {
  if (priceMicro <= 0n) return 0n;
  return (microUsd * UNIT) / priceMicro;
}

/** Current oracle price and the three level prices, in dollars and planck. */
export async function feeSchedule(api: ApiPromise): Promise<FeeSchedule> {
  const q = api.query.zoozEconomy as any;
  const [price, target, level2, level3] = await Promise.all([
    q.priceMicroUsd(),
    q.targetFeeMicroUsd(),
    q.level2FeeMicroUsd?.() ?? Promise.resolve({ toBigInt: () => 200_000n, toNumber: () => 200_000 }),
    q.level3FeeMicroUsd?.() ?? Promise.resolve({ toBigInt: () => 500_000n, toNumber: () => 500_000 }),
  ]);
  const priceMicro = price.toBigInt();
  const l1 = target.toBigInt();
  const l2 = typeof level2.toBigInt === "function" ? level2.toBigInt() : 200_000n;
  const l3 = typeof level3.toBigInt === "function" ? level3.toBigInt() : 500_000n;
  return {
    priceUsd: Number(priceMicro) / 1e6,
    level1Usd: Number(l1) / 1e6,
    level2Usd: Number(l2) / 1e6,
    level3Usd: Number(l3) / 1e6,
    level1Zooz: zoozFor(l1, priceMicro).toString(),
    level2Zooz: zoozFor(l2, priceMicro).toString(),
    level3Zooz: zoozFor(l3, priceMicro).toString(),
  };
}

/** `paymentInfo` of `tx`, in planck and dollars at the current oracle price. */
export async function paymentQuote(api: ApiPromise, tx: { paymentInfo: (from: string) => Promise<{ partialFee: { toBigInt: () => bigint } }> }, from: string) {
  const [info, schedule] = await Promise.all([tx.paymentInfo(from), feeSchedule(api)]);
  const zooz = info.partialFee.toBigInt();
  return {
    zooz: zooz.toString(),
    usd: (Number(zooz) / 1e9) * schedule.priceUsd,
    schedule,
  };
}
