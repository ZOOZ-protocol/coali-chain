// Local migration rehearsal: read testnet 213 (read-only), apply the catalog on top of
// those 36 categories, report added / skipped / IL backfill. Never writes to the testnet.
// Usage: node rehearse-216-migration-local.mjs [wss://rpc.testnet.zooz.network]

import { readFile } from "node:fs/promises";
import { ApiPromise, WsProvider } from "@polkadot/api";

const ws = process.argv[2] ?? "wss://rpc.testnet.zooz.network";
const api = await ApiPromise.create({ provider: new WsProvider(ws), noInitWarn: true });

const spec = api.runtimeVersion.specVersion.toNumber();
if (spec !== 213) {
  await api.disconnect();
  throw new Error(`expected testnet spec 213, got ${spec}`);
}

const catalogSrc = await readFile(new URL("../../pallets/coali-ledger/src/catalog.rs", import.meta.url), "utf8");
const catalog = [...catalogSrc.matchAll(/\((\d+), b"([a-z0-9_]+)", (\d+), \*b"([A-Z]{2})"\)/g)].map((m) => ({
  id: Number(m[1]),
  key: m[2],
  domain: Number(m[3]),
  country: m[4],
}));

const live = [];
for (const [k, v] of await api.query.coaliLedger.categories.entries()) {
  const c = v.unwrap();
  live.push({
    id: k.args[0].toNumber(),
    key: new TextDecoder().decode(c.key.toU8a(true)),
    kind: c.kind.isPosition ? "position" : "domain",
    domain: c.domain.isSome ? c.domain.unwrap().toNumber() : null,
    country: c.country?.isSome ? new TextDecoder().decode(c.country.unwrap().toU8a()) : null,
  });
}
live.sort((a, b) => a.id - b.id);

const decisions = [];
for (const [k, v] of await api.query.coaliLedger.decisions.entries()) {
  const d = v.unwrap();
  decisions.push({
    id: k.args[0].toHex(),
    category: d.category.toNumber(),
  });
}

const trusts = [];
for (const k of await api.query.coaliLedger.trustEdges.keys()) {
  trusts.push({
    category: k.args[2].toNumber(),
  });
}

await api.disconnect();

if (live.length !== 36) throw new Error(`expected 36 live categories, got ${live.length}`);
if (decisions.length !== 237) throw new Error(`expected 237 live decisions, got ${decisions.length}`);
if (trusts.length !== 34) throw new Error(`expected 34 live trusts, got ${trusts.length}`);

const before = new Map(live.map((c) => [c.id, { ...c }]));
const registry = new Map(live.map((c) => [c.id, { ...c }]));

const pairKey = (key, country) => `${key}|${country ?? ""}`;
const taken = () => {
  const set = new Set();
  for (const c of registry.values()) {
    if (c.kind === "position") set.add(pairKey(c.key, c.country));
  }
  return set;
};

let ilAdded = 0;
for (const c of registry.values()) {
  if (c.kind === "position" && c.country == null) {
    c.country = "IL";
    ilAdded += 1;
  }
}

let added = 0;
let skipped = 0;
const skipReasons = { id: 0, keyCountry: 0 };
for (const row of catalog) {
  if (registry.has(row.id)) {
    skipped += 1;
    skipReasons.id += 1;
    continue;
  }
  if (taken().has(pairKey(row.key, row.country))) {
    skipped += 1;
    skipReasons.keyCountry += 1;
    continue;
  }
  registry.set(row.id, {
    id: row.id,
    key: row.key,
    kind: "position",
    domain: row.domain,
    country: row.country,
  });
  added += 1;
}

const rewritten = [];
for (const [id, old] of before) {
  const now = registry.get(id);
  if (!now) {
    rewritten.push({ id, reason: "missing after migration" });
    continue;
  }
  if (now.key !== old.key) rewritten.push({ id, reason: `key ${old.key} -> ${now.key}` });
  if (now.kind !== old.kind) rewritten.push({ id, reason: "kind changed" });
  if (now.domain !== old.domain) rewritten.push({ id, reason: "domain changed" });
  if (old.country != null && now.country !== old.country) {
    rewritten.push({ id, reason: `country ${old.country} -> ${now.country}` });
  }
}

const pairs = new Map();
const duplicates = [];
for (const c of registry.values()) {
  if (c.kind !== "position") continue;
  const p = pairKey(c.key, c.country);
  if (pairs.has(p)) duplicates.push({ pair: p, ids: [pairs.get(p), c.id] });
  else pairs.set(p, c.id);
}

const KNOWN_UNCATEGORIZED = new Set([
  "0x5beb6fd5774c409f816b372b727a32d5",
  "0x71a57fe76dca4ad2b9f7d9f3ac680988",
]);
const unresolvedDecisions = decisions.filter((d) => !registry.has(d.category));
const knownExceptions = unresolvedDecisions.filter(
  (d) => KNOWN_UNCATEGORIZED.has(d.id) && d.category === 0,
);
const unexpectedUnresolved = unresolvedDecisions.filter(
  (d) => !(KNOWN_UNCATEGORIZED.has(d.id) && d.category === 0),
);
const unresolvedTrusts = trusts.filter((t) => !registry.has(t.category));
const id36 = registry.get(36);

const report = {
  spec,
  liveCategories: live.length,
  decisions: decisions.length,
  trusts: trusts.length,
  catalog: catalog.length,
  added,
  skipped,
  skipReasons,
  ilAdded,
  rewritten: rewritten.length,
  duplicates: duplicates.length,
  unresolvedDecisions: unresolvedDecisions.length,
  knownExceptions: knownExceptions.length,
  unexpectedUnresolved: unexpectedUnresolved.length,
  unresolvedTrusts: unresolvedTrusts.length,
  id36: id36?.key ?? null,
  after: registry.size,
  decisionCategories: [...new Set(decisions.map((d) => d.category))].sort((a, b) => a - b),
  trustCategories: [...new Set(trusts.map((t) => t.category))].sort((a, b) => a - b),
};

console.log(JSON.stringify(report, null, 2));

if (rewritten.length || duplicates.length || unexpectedUnresolved.length || unresolvedTrusts.length) {
  throw new Error("migration rehearsal failed");
}
if (knownExceptions.length !== 2) {
  throw new Error(`expected 2 known category-0 exceptions, got ${knownExceptions.length}`);
}
if (decisions.length - unresolvedDecisions.length !== 235) {
  throw new Error(`expected 235 resolved decisions, got ${decisions.length - unresolvedDecisions.length}`);
}
if (id36?.key !== "army_spokesperson") throw new Error("id 36 key changed");
if (ilAdded !== 12) throw new Error(`expected 12 IL backfills, got ${ilAdded}`);
console.log("216 local migration rehearsal passed");
