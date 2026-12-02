// Who signs a chain_outbox vote. A wallet user's direct vote is never signed here.
export function voteSigningPlan(payload) {
  const kind = payload?.kind;
  if (payload?.signed_by === "wallet") {
    if (kind !== "Direct") throw new Error("wallet signature is only valid for a direct vote");
    if (!payload.voter_signature || !payload.voter_public) throw new Error("wallet vote is missing its signature");
    return "wallet";
  }
  if (kind === "Direct" && payload?.has_wallet) {
    throw new Error("refusing to server-sign a direct vote for a wallet user");
  }
  return "relayer";
}
