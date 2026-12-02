// Who signs a chain_outbox vote.
// allowUnsignedWalletDirect is true only while platform_settings.wallet_vote_signature_required
// is not true: the phone cannot sign yet, so the relayer signs that direct vote.
export function voteSigningPlan(payload, { allowUnsignedWalletDirect = false } = {}) {
  const kind = payload?.kind;
  if (payload?.signed_by === "wallet") {
    if (kind !== "Direct") throw new Error("wallet signature is only valid for a direct vote");
    if (!payload.voter_signature || !payload.voter_public) throw new Error("wallet vote is missing its signature");
    return "wallet";
  }
  if (kind === "Direct" && payload?.has_wallet && !allowUnsignedWalletDirect) {
    throw new Error("refusing to server-sign a direct vote for a wallet user");
  }
  return "relayer";
}
