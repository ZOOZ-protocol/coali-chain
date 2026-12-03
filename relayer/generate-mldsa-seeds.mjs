#!/usr/bin/env node
// Generate 32-byte ML-DSA seeds for the four attester roles.
// Writes ONLY under deploy/secrets/ (gitignored). Never prints full seeds.
import { randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { u8aToHex } from "@polkadot/util";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "deploy", "secrets");
mkdirSync(outDir, { recursive: true });

const NAMES = [
  "ATTESTER_MLDSA_SEED",
  "TRUST_ATTESTER_MLDSA_SEED",
  "IDENTITY_ATTESTER_MLDSA_SEED",
  "KYC3_ATTESTER_MLDSA_SEED",
];

const lines = [`# Generated ${new Date().toISOString()} — DO NOT COMMIT`, ""];
for (const name of NAMES) {
  const seed = randomBytes(32);
  lines.push(`${name}=${u8aToHex(seed)}`);
}
const out = join(outDir, "mldsa-attester-seeds.env");
if (existsSync(out) && !process.argv.includes("--force")) {
  console.error(`refusing to overwrite ${out} (pass --force)`);
  process.exit(1);
}
writeFileSync(out, lines.join("\n") + "\n", { mode: 0o600 });
console.log(`wrote ${out} (${NAMES.length} seeds). Load with: set -a && source ${out} && set +a`);
