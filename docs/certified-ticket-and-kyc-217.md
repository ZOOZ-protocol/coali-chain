# Runtime 217 — KYC calls and certified tickets

For the website agent building the ZOOZ gateway. Live testnet is still **213**. These calls exist only after runtime **217**. Chain tag on this testnet: `coali-01`. SS58 prefix: 42.

The chain stores **no person code** and **no person country**. Anti-duplicate is done off chain by the gateway. A vote ticket carries `counts_as_national`, a boolean the gateway sets for the target position. A trust ticket carries no country field.

**3 V format, 27 Dec 2026.** Lev answered points A to H. The website agent reads the section at the end of this file. Nothing here is live. Live testnet is still 213.

Hybrid proofs stay optional while `HybridRequired` is false. Classic sr25519 is accepted.

## KYC storage

Map: `identity.kycAttestations(kyc_address) -> Vec<KycRecord>`

```
KycRecord {
  attestation_id: u32,      // starts at 0 on that address, then increments
                            // never resets, even after erase_kyc
  level: u8,                // 1, 2 or 3
  over_18: bool,
  attester: AccountId,
  attested_at: u64,         // unix millis
  expires_at: u64,          // unix millis, document expiry, at most now + 10 years
  certified_zooz: bool      // snapshot at write time; readers recompute it live
  app_id: Option<u32>       // app that wrote the record; None for the foundation gateway
}
```

No country field. No person code field.

## KYC calls

All KYC writes are signed by the attester, except `erase_kyc` and `expire_kyc`.

### `identity.attest_kyc(kyc_address, level, over_18, expires_at)`

- Call index 5
- `kyc_address`: dedicated KYC sub-address, never the person's wallet
- `level`: 1, 2 or 3
- `over_18`: bool
- `expires_at`: unix millis, strictly after chain time and at most now + 10 years
- Several attestations may sit on the same KYC address, at most 16
- One active attestation per app on the same KYC address; a new write from that app replaces the previous one
- Uncertified attestations stop at 8, so a certified KYC can still write
- KYC from a suspended app reads as uncertified and does not occupy a slot
- The chain does not refuse a second address for the same person
- Event: `KycAttested { kyc_address, attestation_id, level, over_18, attester, expires_at, certified_zooz }`

SDK: `attestKycCall(api, kycAddress, level, over18, expiresAt)`

### `identity.revoke_kyc(kyc_address, attestation_id)`

- Call index 6
- Signed by the attester who wrote that attestation, including after the app is suspended
- Event: `KycRevoked { kyc_address, attestation_id, attester }`

### `identity.force_revoke_kyc(kyc_address, attestation_id)`

- Call index 7
- Admin / sudo only

### `identity.erase_kyc()`

- Call index 8
- Signed by the KYC sub-address holder
- Removes every attestation on that address
- `attestation_id` keeps counting; the next write does not reuse an old id
- Old votes and trusts stay; they are not linked back to the KYC address
- Event: `KycErased { kyc_address }`
- Gateway erasure of the off-chain person code and country is a separate off-chain step. The exact signed message is below.

SDK: `eraseKycCall(api)`

## Gateway erasure request

The holder asks the ZOOZ gateway to delete the off-chain person code and country. This message is **not** an extrinsic. The chain never sees it. The on-chain `identity.erase_kyc()` stays a separate call, signed and paid by the same KYC sub-address.

The signer is the KYC sub-address, never the person's real wallet.

Signature domain / context bytes: `zooz/identity/erase/v1`

SCALE payload signed by the KYC sub-address:

```
(
  context: Bytes,             // "zooz/identity/erase/v1"
  chain_tag: [u8; 8],         // "coali-01" on this testnet
  genesis_hash: Hash,         // block_hash(0) of this chain
  gateway_id: u32,            // gateway that must receive this message
  kyc_address: AccountId,     // must equal the signer
  nonce: u32,                 // must equal the gateway erase nonce of this kyc_address
  expires_at: u64             // unix millis
)
```

Rules the gateway applies:

- The sr25519 signature must verify for `kyc_address`
- `kyc_address` must be the signer
- `gateway_id` must equal the id of the gateway that receives the message
- `chain_tag` and `genesis_hash` must match this chain
- `expires_at` must be strictly after gateway time, and at most gateway time + 24 hours
- `nonce` starts at 0 for a KYC address the gateway has never erased
- The gateway nonce never resets to zero, even after an erasure
- After a successful erase, the gateway stores `nonce + 1` for that address, in the same operation that deletes the person code
- The signed message names the gateway that receives it: `gateway_id` is in the payload
- A reused nonce, a wrong genesis, a wrong gateway, or an expired message is refused
- The gateway then deletes the stored person code and country for that KYC address
- Old votes and trusts stay on chain, unlinked

`Bytes` encoding is the same as the tickets: compact length plus the raw context bytes. In polkadot.js, pass the context as hex (`0x7a6f6f7a2f6964656e746974792f65726173652f7631` for `zooz/identity/erase/v1`).

The signature is a bare sr25519 signature over the SCALE payload, or `{ Sr25519: "0x…" }` if the wallet returns a `MultiSignature`.

### `identity.expire_kyc(kyc_address, attestation_id)`

- Call index 9
- Anyone may sign
- Succeeds only when chain time `>= expires_at`
- Event: `KycExpired { kyc_address, attestation_id }`

The old yes/no call `proofOfTrust.attest_identity` is unchanged.

## App registry deposit

The deposit is a caution. It stays held while the app exists, including after certification.

### `identity.register_app(company)`

- Call index 0
- Holds the current deposit on the owner. The starting amount is **100 ZOOZ**
- The amount is stored on the app. A later change of the setting does not change this hold
- Event: `AppRegistered { app_id, owner }`

### `identity.set_app_attester(app_id, attester, expires_at, attester_signature)`

- Call index 1
- Signed by the app owner
- `attester_signature` is the attester's sr25519 signature over
  `("zooz/identity/attester/v2", chain_tag, app_id, owner, nonce, expires_at)`
- `nonce` is `identity.attesterConsentNonce(attester)`, starting at 0
- `expires_at` is unix millis, strictly after chain time, at most now + 24 hours
- A successful bind, and `release_app_attester`, increment that nonce, so an old signature cannot be reused
- A foundation identity attester cannot be bound to an app
- Binding the same attester again keeps `identity_attester_approved`
- Binding a different attester on a certified app sets `identity_attester_approved` to `false` until the foundation approves again
- Event: `AppAttesterSet { app_id, attester }`. If approval drops: `AppIdentityAttesterApprovalSet { app_id, approved: false }`

### `identity.close_app(app_id)`

- Call index 10
- Signed by the app owner
- A suspended app cannot close. Its caution stays held on the still-open record
- Otherwise the stored deposit is refunded. Certification does not refund the deposit
- After close, the app row and the attester link are gone. KYC written by that app stay on chain, occupy no slot, and can be purged
- Events: `AppClosed`, and `AppDepositRefunded`

### `identity.release_app_attester(attester)`

- Call index 11
- Admin / sudo only
- Frees a taken attester address, including after a squat or a suspension
- Does not itself clear `identity_attester_approved`. A later `set_app_attester` does, because the stored attester changes

### `identity.purge_suspended_kyc(kyc_address)`

- Call index 12
- Admin / sudo only
- Removes every KYC on that address written by a suspended app, or by an app that no longer exists

### `identity.set_app_deposit(amount)`

- Call index 13
- Admin / sudo only
- Sets the deposit required of apps registered after this call
- Existing apps keep the amount held at their registration
- No new chain version is required
- Event: `AppDepositSet { amount }`

## Certified vote ticket

Context bytes: `zooz/ticket/vote/v2` for a classic ticket, `zooz/ticket/vote/v2-hybrid` for a hybrid ticket.

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/vote/v2"
  chain_tag: [u8; 8],             // "coali-01"
  genesis_hash: Hash,             // block_hash(0) of this chain
  decision_id: [u8; 16],
  voter: AccountId,
  nullifier: [u8; 32],
  level: u8,                      // 1..=3
  over_18: bool,                  // must be true
  counts_as_national: bool,       // gateway decision for the target position
  gateway_id: u32,                // KYC gateway that issued the ticket; 0 if the issuer is an approved app
  nonce: u32,                     // must equal CertifiedVoteTicketNonces[voter]
  expires_at: u64                 // unix millis, at most now + 24 hours
)
```

A hybrid ticket uses the same fields, with context `zooz/ticket/vote/v2-hybrid` and one extra field: `blake2_256(mldsa_pk)`.

Ticket attached to the call:

```
CertifiedVoteTicket {
  nullifier: [u8; 32],            // all-zero refused
  level: u8,
  over_18: bool,                  // must be true
  attester: AccountId,            // ticket issuer
  counts_as_national: bool,
  gateway_id: u32,
  nonce: u32,
  expires_at: u64,
  signature: UserProof            // Classic(sr25519) or Hybrid { classic, mldsa_pk, mldsa_sig }
}
```

The chain cannot read the KYC expiry of the voter: the KYC lives on a sub-address that is never linked to the wallet. The on-chain rule is the 24-hour ticket cap. The issuer must also cap `expires_at` at the KYC expiry.

### `coaliLedger.record_certified_vote(decision_id, voter, commitment, kind, voter_signature, ticket)`

- Call index 15
- Signed by the ledger attester that registered the decision
- The voter still signs the existing vote payload (`coali/vote/v1` or `coali/vote/v2`)
- The ticket issuer must be a certified ticket issuer
- The same nullifier cannot be used twice on that decision (`NullifierUsed`)
- The vote increments `voteCount`. It increments `threeVVoteCount` only when all three checks are green
- `record_vote` stays available for relayers and increments `voteCount` only
- `certifiedVoteCount`, `uncertifiedVoteCount` and `CertifiedVoteRecorded` are replaced in 217

One vote always counts as 1. There is no level weight.

## Certified trust ticket

Context bytes: `zooz/ticket/trust/v2` for a classic ticket, `zooz/ticket/trust/v2-hybrid` for a hybrid ticket.

SCALE payload signed by the ticket issuer:

```
(
  context: Bytes,                 // "zooz/ticket/trust/v2"
  chain_tag: [u8; 8],
  genesis_hash: Hash,             // block_hash(0) of this chain
  truster: AccountId,
  trusted: AccountId,
  category: u32,
  nullifier: [u8; 32],
  level: u8,
  over_18: bool,                  // must be true
  gateway_id: u32,                // KYC gateway that issued the ticket; 0 if the issuer is an approved app
  nonce: u32,                     // must equal the trust call nonce
  expires_at: u64                 // unix millis, at most now + 24 hours
)
```

A hybrid ticket uses context `zooz/ticket/trust/v2-hybrid` and appends `blake2_256(mldsa_pk)`. The trust ticket has no country field.

```
CertifiedTrustTicket {
  nullifier: [u8; 32],
  level: u8,
  over_18: bool,
  attester: AccountId,
  gateway_id: u32,
  nonce: u32,
  expires_at: u64,
  signature: UserProof
}
```

### `coaliLedger.record_certified_trust(truster, trusted, category, action, nonce, truster_signature, ticket)`

- Call index 16
- `ticket` is required on `Give`, omitted on `Revoke`
- Trusts carry the same 3 V checks as votes
- `record_trust` stays available for relayers

## End date

### `coaliLedger.change_ends_at(decision_id, ends_at)`

- Call index 17
- Signed by the ledger attester that registered the decision
- Allowed only while `voteCount == 0`
- After the first vote: `EndDateLocked`
- `ends_at` must still satisfy the minimum voting period

## Relayer path that must keep working

These calls are unchanged:

- `coaliLedger.register_decision`
- `coaliLedger.record_vote`
- `coaliLedger.record_trust`
- `coaliLedger.publish_snapshot`

Existing votes and trusts on the live chain migrate with all three V grey. They stay in `voteCount`. `threeVVoteCount` starts at 0.

## Encoding notes for the gateway

`Bytes` in the ticket payload is compact length plus the raw context bytes. The Rust tuple `.encode()` does this. In polkadot.js, a raw `Uint8Array` passed as `Bytes` is treated as already SCALE-encoded: pass the context as hex (`0x7a6f6f7a2f7469636b65742f766f74652f7632` for `zooz/ticket/vote/v2`).

`UserProof::Classic` is a `MultiSignature`, not a bare 64-byte signature:

```
{ Classic: { Sr25519: "0x…" } }
```

`UserProof::Hybrid` is `{ classic: { Sr25519: "0x…" }, mldsaPk, mldsaSig }`. A classic ticket is refused when `HybridRequired` is true, when `AttesterPqRequired` is true, or when the ticket issuer already has a key in `AccountPqKeys`. A hybrid ticket must use the registered ML-DSA key when one is present. An attester who already has an ML-DSA key must also attach `CheckPqSignature` on the extrinsic itself. That is separate from the ticket signature.

Vote, trust and PQ signing payloads are unchanged. Genesis hash is mixed only into these ticket v2 payloads.

The voter signature on `record_certified_vote` is the existing vote proof (`coali/vote/v1` or `coali/vote/v2`). The ticket signature is a second signature, by the ticket issuer, over the ticket payload above.

## What the gateway must not put on chain

- person code
- person country
- name, document number, document image
- the link between the real wallet and the KYC address

## 3 V certification model (Lev, 27 Dec 2026)

This section is the format the website agent reads. One vote always counts as 1. Trusts use the same three checks.

### Rules

1. One vote counts as 1. Level weights 1 / 0.8 / 0.6 are removed from the runtime, the SDK, the Explorer and the docs. `weight_millis` and `certifiedVoteWeight` are gone.
2. Nobody is forced through ZOOZ. A builder chooses freely: users sign themselves (wallet, even an invisible wallet inside the app), or the builder uses the ZOOZ gateway, or the builder signs the votes for its users. Nothing is forbidden. Everything that can be verified is displayed.
3. Each vote and each trust shows three checks, always in this order: KYC, anti-duplicate, signed by the person.
4. Several independent KYC gateways, each with its own key. The ZOOZ key is never given to another gateway. The public name of each gateway is stored on chain when the foundation approves it.
5. The creator of a decision may optionally set what it requires to vote, for example KYC L2 and 3 V. Default: open to everyone. The requirement locks at the first vote, like `change_ends_at`.
6. A decision shows two counts: **3 V** and **all votes**. The reader chooses.
7. No personal data on chain.
8. Later, not in 217: a shared anti-duplicate key among validators, and the fingerprint match described below.

Green V = verified by the chain. Grey V = not done, or impossible to verify. The Explorer shows only what can be verified.

Mockup: `~/Desktop/ZOOZ-CRM-BANK/mockups/explorer-3v/index.html`. Explorer languages: English and French.

### The three checks

**KYC.** Green when the vote or trust carries a ticket from a certified issuer, level 1, 2 or 3. The popover shows the level and who attested it: the public gateway name, or the approved app. A vote with no ticket: grey.

**Anti-duplicate.** Green when the ticket comes from an approved gateway whose declaration is `ZOOZ` or `independent`. The popover shows the gateway name. For an independent gateway it also says: anti-duplicate is guaranteed only inside this gateway. Grey when there is no ticket, or the gateway declared `none`.

**Signed by the person.** Green only when both are true:
- the chain checked a signature of the voter or truster account;
- the app that submitted the call is ZOOZ-certified for the current version.

Certifying an app means ZOOZ read its code and verified that it never keeps the user's private key, including an invisible wallet. The certification is tied to one version. The chain stores: version, version date, verification date. The builder must submit every new version before publication. If that does not happen, the foundation withdraws the certification and the third V of that app turns grey.

A vote or trust sent by the app without the person's signature is accepted. Its third V is grey. The call is `record_vote_by_app` / `record_trust_by_app`, and the certified variants without a person signature.

A vote with no ticket counts in **all votes**. All three V are grey.

### Totals

Anti-duplicate is guaranteed only inside one gateway.

The Explorer, the API and the SDK never add votes from different gateways into one "no duplicate" total. They show the totals gateway by gateway, for example "300 000 via gateway A, 200 000 via gateway B", with the mention "duplicates possible between gateways".

A combined "no duplicate" total exists only for votes that passed through the same gateway.

The same rule applies to rankings by country and by position.

A person with a KYC at two gateways can still cast two 3 V votes in 217, from two voter addresses, because each gateway issues its own nullifier. The chain refuses only the same nullifier twice, and the same voter address twice, on one decision. The Explorer must not present a cross-gateway sum as duplicate-free.

### Storage

No person code, no country, no name, no document, no KYC address on the vote or the trust.

```
KycGateway {
  id: u32,                    // stable, never reused. 0 is reserved: no gateway
  key: AccountId,             // current signing key
  name: Bytes,                // public name, stored at approval
  anti_duplicate: u8,         // 0 = none, 1 = ZOOZ, 2 = independent
  approved: bool
}

AppPersonSignCert {
  attester: AccountId,        // ledger attester of the app
  version: Bytes,             // exact version that was read
  version_date: u64,          // unix millis of that version
  verified_at: u64            // unix millis of the ZOOZ review
}

VoteThreeV {
  nullifier: [u8; 32],        // zero when the vote has no ticket
  level: u8,                  // 0 when the vote has no ticket
  over_18: bool,
  attester: AccountId,        // ticket issuer, or the app when there is no ticket
  gateway_id: u32,            // 0 when there is no gateway
  counts_as_national: bool,   // kept
  person_signed: bool,        // voter signature was checked
  app_version: Bytes          // certified version at vote time; empty if none
}

DecisionRules {
  ends_at: Option<u64>,
  max_voters: u32,
  min_kyc_level: Option<u8>,  // None = open
  require_three_v: bool       // false = open
}

ThreeVVoteCount: map DecisionId -> u32
VoteCount: every vote, each worth 1
```

`CertifiedVoteCount`, `UncertifiedVoteCount`, `CertifiedVoteWeight` and `weight_millis` are removed. Trust records use the same 3 V fields and drop `weight_millis`.

The third V is read live: if the app certification is withdrawn, or the stored version is no longer the certified version, the V is grey even if `person_signed` is true.

KYC certification stays live as already decided: a KYC is certified only if it was written certified, the app or gateway is still certified, and the attester on the record is still the attester in place.

### Calls added in 217

Foundation / sudo:

- `approve_kyc_gateway(id, key, name, anti_duplicate)`
- `set_kyc_gateway_key(id, key)` — rotates the key, never publishes the ZOOZ key
- `withdraw_kyc_gateway(id)`
- `certify_app_person_sign(attester, version, version_date, verified_at)`
- `withdraw_app_person_sign(attester)`

Decision creator, only while `voteCount == 0`:

- `set_decision_requirements(decision_id, min_kyc_level, require_three_v)`

App, without the person's signature:

- `record_vote_by_app(decision_id, voter, commitment, kind)`
- `record_certified_vote_by_app(decision_id, voter, commitment, kind, ticket)`
- `record_trust_by_app(truster, trusted, category, action, nonce)`
- `record_certified_trust_by_app(truster, trusted, category, action, nonce, ticket)`

`record_vote`, `record_certified_vote`, `record_trust` and `record_certified_trust` keep the person signature. Call indices of the new calls follow the last current index.

### Events

`VoteRecorded` stays. `CertifiedVoteRecorded` is replaced by:

```
VoteThreeV {
  decision_id,
  voter,
  nullifier,            // stays visible
  level,
  attester,
  gateway_id,
  person_signed,
  counts_as_national
}
```

Trusts get the same 3 V event. No personal data in the event.

### Explorer API

`GET /api/vote` returns:

```
threeV: {
  kyc: { ok, level, attester, attesterName, gatewayId },
  antiDuplicate: { ok, kind, gatewayName, scope },
  personSigned: { ok, appCertified, version, versionDate, verifiedAt }
}
```

`scope` is `"gateway"` when the anti-duplicate V is green. The popover for an independent gateway says the guarantee stops at that gateway.

`GET /api/decision/:id` returns `votes` (all votes), `threeVVotes`, `requirements`, and `byGateway`: a list of `{ gatewayId, name, votes, threeV }` plus the mention that duplicates are possible between gateways. It does not return a cross-gateway duplicate-free total. `certifiedWeightMillis` is gone.

Country and position rankings use the same per-gateway split.

Votes page, decision header and builder page follow the mockup. The builder page also shows the certified version, version date and verification date when the third V can be green.

### Tickets

Vote ticket payload:

```
(context, chain_tag, genesis_hash, decision_id, voter, nullifier,
 level, over_18, counts_as_national, gateway_id, nonce, expires_at)
```

Trust ticket payload adds `gateway_id` the same way. Hybrid tickets still append `blake2_256(mldsa_pk)`.

`person_signed` is not a ticket field. The chain sets it from the call.

`counts_as_national` stays. National and international certified counts stay.

The nullifier stays visible in events. The chain still does not define how a gateway computes it.

### Fees

A certified vote costs the same as a normal vote, alone or inside a batch. A vote sent by the app without the person's signature uses the same fee class as the matching signed call, minus the person proof bytes that are absent. The 3 V checks do not add a second fee.

### SDK

- No level weights
- Read gateways, app person-sign certification, decision requirements, and `threeV`
- `recordVoteByApp` and the other unsigned calls
- Totals helpers never merge two gateways into one duplicate-free number
- Israel 3 and Emunify keep working with today's signed calls. A green third V also needs the ZOOZ certification of that app version. If the app signs for its users, the third V stays grey and the vote still counts as 1

### Migration from live 213

Votes and trusts already on chain have no ticket. They migrate with all three V grey. They stay counted in `voteCount`. `threeVVoteCount` starts at 0.

### After 217 — fingerprint match between gateways

Not implemented in 217. The runtime must be able to store the result later without rewriting vote records.

Design:

1. Two gateways that both accept the match each recompute their person fingerprints with a key created only for this match.
2. A neutral service receives those fingerprints, returns the list of duplicates, then deletes everything it received. Neither gateway sees the passports or the list of the other. The service does not keep the fingerprints.
3. The two gateways sign the result. The signed result is written on chain: the two gateway ids, the decision or the scope, the duplicate count, the hash of the result, the two signatures.
4. The Explorer then shows "anti-duplicate verified between A and B". Those duplicates count once.

GDPR guarantees: no passport, no person code and no gateway list is published. The common key is not the ZOOZ KYC key and is not reused for another purpose. Deletion by the neutral service is part of the procedure. The chain stores the signed result, not the fingerprints.

What 217 must leave ready, so the later update is not a heavy migration:

- stable `gateway_id` on every certified vote and trust
- per-gateway counts that can later subtract a published duplicate count
- a reserved event shape for `GatewayMatchRecorded { gateway_a, gateway_b, scope, duplicate_count, result_hash }`
- no person identifier added to the vote record

Until that match exists, totals stay split by gateway.
