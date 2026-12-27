use crate::{
	commitment_of, mock::*, parse_totals, DecisionContent, DecisionInfo, DecisionRules, DecisionRulesOf,
	Decisions, Electorate, Error, Event, HybridRequired, LatestSnapshot, RecountOf, Reveal, SnapshotInfo,
	SnapshotProofs, SnapshotTotals, Snapshots, TrustAction, TrustEdges, TrustNonces, UserProof, VoteCount,
	VoteKind, VoteLog, Votes, MERKLE_VERSION, Categories, CategoryByKey, CategoryInfo, CategoryKind, CategoryUse,
	Country,
	TrustEdgeApp, TrustReceivedFor, TrustReceivedIn, CATALOG_POSITIONS, DEFAULT_CATEGORIES,
	ML_DSA_65_PK_LEN, CertifiedVoteTicket, CertifiedVotes, ThreeVVoteCount, UncertifiedVoteCount,
	CertifiedCategoryUse, UncertifiedCategoryUse, CertifiedTrustTicket, VoteNullifiers,
};
use frame_support::{assert_noop, assert_ok, traits::Get, BoundedVec};
use fips204::ml_dsa_65;
use fips204::traits::{SerDes, Signer as MlDsaSigner};
use sp_core::Pair;
use sp_runtime::{AccountId32, DispatchError, MultiSignature};

const D1: [u8; 16] = [1; 16];
const CONTENT: &[u8] = br#"{"options":[{"id":"no","text":"No"},{"id":"yes","text":"Yes"}],"question":"Q?"}"#;

fn origin() -> RuntimeOrigin {
	RuntimeOrigin::signed(attester())
}

fn bounded<S: Get<u32>>(b: &[u8]) -> BoundedVec<u8, S> {
	b.to_vec().try_into().unwrap()
}

/// End of voting of test decisions: two hours after the start.
const ENDS: u64 = START + 7_200_000;

fn register_with(id: [u8; 16], ends_at: u64, max_voters: u32) {
	assert_ok!(Ledger::register_decision(origin(), id, bounded(CONTENT), 21, ends_at, max_voters));
}

fn register(id: [u8; 16]) {
	register_with(id, ENDS, 1_000);
}

fn after_end() {
	set_now(ENDS);
}

/// A decision as registered before runtime 204: hash only, no rules, no vote log.
fn register_legacy(id: [u8; 16], content_hash: [u8; 32]) {
	Decisions::<Test>::insert(
		id,
		DecisionInfo { content_hash, category: 21, registered_by: attester(), registered_at: 1, closed: false },
	);
}

fn signed_vote(
	seed: &str,
	decision: [u8; 16],
	commitment: [u8; 32],
	kind: VoteKind,
) -> (AccountId32, UserProof<MultiSignature>) {
	let p = pair(seed);
	let voter = account(&p);
	let payload = Ledger::vote_payload(&decision, &voter, &commitment, kind);
	(voter, UserProof::Classic(MultiSignature::Sr25519(p.sign(&payload))))
}

fn vote(seed: &str, decision: [u8; 16], commitment: [u8; 32]) -> sp_runtime::DispatchResult {
	let (voter, sig) = signed_vote(seed, decision, commitment, VoteKind::Direct);
	Ledger::record_vote(origin(), decision, voter, commitment, VoteKind::Direct, sig)
}

fn mldsa_keypair() -> (ml_dsa_65::PublicKey, ml_dsa_65::PrivateKey) {
	ml_dsa_65::try_keygen().expect("ml-dsa keygen")
}

fn hybrid_vote(
	seed: &str,
	decision: [u8; 16],
	commitment: [u8; 32],
	kind: VoteKind,
) -> (AccountId32, UserProof<MultiSignature>, [u8; ML_DSA_65_PK_LEN]) {
	let p = pair(seed);
	let voter = account(&p);
	let (pk, sk) = mldsa_keypair();
	let pk_bytes = pk.into_bytes();
	let payload = Ledger::vote_payload_v2(&decision, &voter, &commitment, kind, &pk_bytes);
	let mldsa_sig = sk.try_sign(&payload, &[]).expect("ml-dsa sign");
	let proof = UserProof::Hybrid {
		classic: MultiSignature::Sr25519(p.sign(&payload)),
		mldsa_pk: pk_bytes.to_vec().try_into().expect("pk len"),
		mldsa_sig: mldsa_sig.to_vec().try_into().expect("sig len"),
	};
	(voter, proof, pk_bytes)
}

fn hybrid_trust(
	truster_seed: &str,
	trusted: &AccountId32,
	category: u32,
	action: TrustAction,
	nonce: u32,
) -> (AccountId32, UserProof<MultiSignature>) {
	let p = pair(truster_seed);
	let truster = account(&p);
	let (pk, sk) = mldsa_keypair();
	let pk_bytes = pk.into_bytes();
	let payload = Ledger::trust_payload_v2(&truster, trusted, category, action, nonce, &pk_bytes);
	let mldsa_sig = sk.try_sign(&payload, &[]).expect("ml-dsa sign");
	(
		truster,
		UserProof::Hybrid {
			classic: MultiSignature::Sr25519(p.sign(&payload)),
			mldsa_pk: pk_bytes.to_vec().try_into().expect("pk len"),
			mldsa_sig: mldsa_sig.to_vec().try_into().expect("sig len"),
		},
	)
}

fn snapshot(id: [u8; 16], seq: u32, totals: &[u8], is_final: bool) -> sp_runtime::DispatchResult {
	Ledger::publish_snapshot(origin(), id, seq, [1; 32], bounded(totals), is_final)
}

fn signed_trust(
	truster_seed: &str,
	trusted: &AccountId32,
	category: u32,
	action: TrustAction,
	nonce: u32,
) -> (AccountId32, UserProof<MultiSignature>) {
	let p = pair(truster_seed);
	let truster = account(&p);
	let payload = Ledger::trust_payload(&truster, trusted, category, action, nonce);
	(truster, UserProof::Classic(MultiSignature::Sr25519(p.sign(&payload))))
}

fn second_attester() -> AccountId32 {
	let who = account(&pair("Second"));
	assert_ok!(Ledger::add_attester(RuntimeOrigin::root(), who.clone()));
	who
}

#[test]
fn only_attesters_can_write() {
	new_test_ext().execute_with(|| {
		let stranger = RuntimeOrigin::signed(account(&pair("Stranger")));
		assert_noop!(
			Ledger::register_decision(stranger, D1, bounded(CONTENT), 1, ENDS, 10),
			Error::<Test>::NotAttester
		);
	});
}

#[test]
fn admin_manages_attesters_and_removal_is_reported() {
	new_test_ext().execute_with(|| {
		let who = account(&pair("Second"));
		assert_noop!(
			Ledger::add_attester(RuntimeOrigin::signed(attester()), who.clone()),
			DispatchError::BadOrigin
		);
		assert_ok!(Ledger::add_attester(RuntimeOrigin::root(), who.clone()));
		assert_noop!(Ledger::add_attester(RuntimeOrigin::root(), who.clone()), Error::<Test>::AttesterExists);
		Electorate::<Test>::insert(&who, 10);
		assert_ok!(Ledger::register_decision(RuntimeOrigin::signed(who.clone()), D1, bounded(CONTENT), 1, ENDS, 10));
		assert_ok!(Ledger::remove_attester(RuntimeOrigin::root(), who.clone()));
		assert_eq!(Removed::get(), vec![who.clone()]);
		assert_noop!(
			Ledger::register_decision(RuntimeOrigin::signed(who), [2; 16], bounded(CONTENT), 1, ENDS, 10),
			Error::<Test>::NotAttester
		);
	});
}

#[test]
fn decision_registers_once_with_content_and_rules() {
	new_test_ext().execute_with(|| {
		register_with(D1, ENDS, 42);
		let d = Decisions::<Test>::get(D1).unwrap();
		assert_eq!(d.category, 21);
		assert_eq!(d.content_hash, sp_io::hashing::blake2_256(CONTENT));
		assert_eq!(DecisionContent::<Test>::get(D1).unwrap().to_vec(), CONTENT.to_vec());
		assert_eq!(DecisionRulesOf::<Test>::get(D1), Some(DecisionRules { ends_at: Some(ENDS), max_voters: 42, min_kyc_level: None, require_three_v: false }));
		assert_eq!(VoteLog::<Test>::get(D1), Some([0; 32]));
		System::assert_has_event(Event::DecisionRulesSet { decision_id: D1, ends_at: Some(ENDS), max_voters: 42 }.into());
		assert_noop!(
			Ledger::register_decision(origin(), D1, bounded(CONTENT), 1, ENDS, 10),
			Error::<Test>::DecisionExists
		);
	});
}

#[test]
fn vote_is_recorded_once_with_valid_signature() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, sig) = signed_vote("v1", D1, [7; 32], VoteKind::Direct);
		assert_ok!(Ledger::record_vote(origin(), D1, voter.clone(), [7; 32], VoteKind::Direct, sig.clone()));
		assert_eq!(Votes::<Test>::get(D1, &voter).unwrap().commitment, [7; 32]);
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		System::assert_last_event(
			Event::VoteRecorded { decision_id: D1, voter: voter.clone(), commitment: [7; 32], kind: VoteKind::Direct }
				.into(),
		);
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter, [7; 32], VoteKind::Direct, sig),
			Error::<Test>::AlreadyVoted
		);
	});
}

#[test]
fn vote_signature_must_match_every_field() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, sig) = signed_vote("v1", D1, [7; 32], VoteKind::Direct);
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter.clone(), [8; 32], VoteKind::Direct, sig.clone()),
			Error::<Test>::BadVoterSignature
		);
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter.clone(), [7; 32], VoteKind::Inferred, sig.clone()),
			Error::<Test>::BadVoterSignature
		);
		let other = account(&pair("v2"));
		assert_noop!(
			Ledger::record_vote(origin(), D1, other, [7; 32], VoteKind::Direct, sig),
			Error::<Test>::BadVoterSignature
		);
	});
}

#[test]
fn vote_needs_open_known_decision() {
	new_test_ext().execute_with(|| {
		assert_noop!(vote("v1", D1, [7; 32]), Error::<Test>::UnknownDecision);
		register(D1);
		after_end();
		assert_ok!(snapshot(D1, 0, b"{}", true));
		assert_noop!(vote("v1", D1, [7; 32]), Error::<Test>::DecisionClosed);
	});
}

#[test]
fn only_the_registrar_writes_to_its_decision() {
	new_test_ext().execute_with(|| {
		register(D1);
		let rival = RuntimeOrigin::signed(second_attester());
		let (voter, sig) = signed_vote("v1", D1, [7; 32], VoteKind::Direct);
		assert_noop!(
			Ledger::record_vote(rival.clone(), D1, voter, [7; 32], VoteKind::Direct, sig),
			Error::<Test>::NotRegistrar
		);
		assert_noop!(
			Ledger::publish_snapshot(rival.clone(), D1, 0, [0; 32], bounded(b"{}"), true),
			Error::<Test>::NotRegistrar
		);
		assert_noop!(Ledger::raise_max_voters(rival, D1, 5_000), Error::<Test>::NotRegistrar);
	});
}

#[test]
fn votes_are_capped_at_the_declared_eligible_voters() {
	new_test_ext().execute_with(|| {
		register_with(D1, ENDS, 2);
		assert_ok!(vote("v1", D1, [1; 32]));
		assert_ok!(vote("v2", D1, [2; 32]));
		assert_noop!(vote("v3", D1, [3; 32]), Error::<Test>::TooManyVotes);
		assert_noop!(Ledger::raise_max_voters(origin(), D1, 1), Error::<Test>::CapLowered);
		assert_ok!(Ledger::raise_max_voters(origin(), D1, 3));
		System::assert_last_event(Event::DecisionRulesSet { decision_id: D1, ends_at: Some(ENDS), max_voters: 3 }.into());
		assert_ok!(vote("v3", D1, [3; 32]));
	});
}

#[test]
fn the_vote_log_chains_every_vote_in_order() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (a, _) = signed_vote("v1", D1, [1; 32], VoteKind::Direct);
		let (b, _) = signed_vote("v2", D1, [2; 32], VoteKind::Direct);
		assert_ok!(vote("v1", D1, [1; 32]));
		assert_ok!(vote("v2", D1, [2; 32]));
		let expected = Ledger::next_vote_log(&Ledger::next_vote_log(&[0; 32], &a, &[1; 32], VoteKind::Direct), &b, &[2; 32], VoteKind::Direct);
		assert_eq!(VoteLog::<Test>::get(D1), Some(expected));
	});
}

#[test]
fn snapshots_are_sequential_and_final_closes() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_noop!(snapshot(D1, 1, b"{}", false), Error::<Test>::SnapshotOutOfOrder);
		assert_ok!(snapshot(D1, 0, b"{}", false));
		assert_ok!(vote("v1", D1, [1; 32]));
		after_end();
		assert_ok!(snapshot(D1, 1, br#"{"yes":1}"#, true));
		assert_eq!(LatestSnapshot::<Test>::get(D1), Some(1));
		assert!(Decisions::<Test>::get(D1).unwrap().closed);
		assert_noop!(snapshot(D1, 2, br#"{"yes":1}"#, true), Error::<Test>::DecisionClosed);
	});
}

#[test]
fn snapshot_totals_must_add_up_to_the_votes_on_chain() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_ok!(vote("v1", D1, [1; 32]));
		assert_ok!(vote("v2", D1, [2; 32]));
		assert_noop!(snapshot(D1, 0, br#"{"no":0,"yes":1000000}"#, false), Error::<Test>::TotalsNotVoteCount);
		assert_noop!(snapshot(D1, 0, br#"{"yes":1}"#, false), Error::<Test>::TotalsNotVoteCount);
		assert_noop!(snapshot(D1, 0, br#"{"yes": 2}"#, false), Error::<Test>::BadTotals);
		let totals = br#"{"no":2}"#;
		assert_ok!(snapshot(D1, 0, totals, false));
		let info = Snapshots::<Test>::get(D1, 0).unwrap();
		assert_eq!(info.totals_hash, sp_io::hashing::blake2_256(totals));
		assert_eq!(SnapshotTotals::<Test>::get(D1, 0).unwrap().to_vec(), totals.to_vec());
		let proof = SnapshotProofs::<Test>::get(D1, 0).unwrap();
		assert_eq!(proof.vote_count, 2);
		assert_eq!(proof.vote_log, VoteLog::<Test>::get(D1));
		assert_eq!(proof.merkle_version, MERKLE_VERSION);
	});
}

#[test]
fn final_snapshot_waits_for_the_end_of_voting() {
	new_test_ext().execute_with(|| {
		register_with(D1, ENDS, 10);
		assert_ok!(snapshot(D1, 0, b"{}", false));
		assert_noop!(snapshot(D1, 1, b"{}", true), Error::<Test>::VotingNotEnded);
		after_end();
		assert_ok!(snapshot(D1, 1, b"{}", true));
	});
}

#[test]
fn legacy_content_is_accepted_only_if_it_matches_the_hash() {
	new_test_ext().execute_with(|| {
		let hash = sp_io::hashing::blake2_256(CONTENT);
		assert_noop!(Ledger::publish_content(origin(), D1, bounded(CONTENT)), Error::<Test>::UnknownDecision);
		register_legacy(D1, hash);
		let rival = second_attester();
		assert_noop!(
			Ledger::publish_content(RuntimeOrigin::signed(account(&pair("Eve"))), D1, bounded(CONTENT)),
			Error::<Test>::NotAttester
		);
		assert_noop!(
			Ledger::publish_content(RuntimeOrigin::signed(rival), D1, bounded(CONTENT)),
			Error::<Test>::NotRegistrar
		);
		assert_noop!(
			Ledger::publish_content(origin(), D1, bounded(b"{\"question\":\"other\"}")),
			Error::<Test>::ContentMismatch
		);
		assert_ok!(Ledger::publish_content(origin(), D1, bounded(CONTENT)));
		assert_eq!(DecisionContent::<Test>::get(D1).unwrap().to_vec(), CONTENT.to_vec());
		assert_noop!(Ledger::publish_content(origin(), D1, bounded(CONTENT)), Error::<Test>::AlreadyPublished);
		// A decision registered from 204 already carries its content.
		register([2; 16]);
		assert_noop!(Ledger::publish_content(origin(), [2; 16], bounded(CONTENT)), Error::<Test>::AlreadyPublished);
	});
}

#[test]
fn legacy_totals_are_accepted_only_if_they_match_the_snapshot() {
	new_test_ext().execute_with(|| {
		register_legacy(D1, [9; 32]);
		let totals = br#"{"no":1,"yes":2}"#;
		assert_noop!(Ledger::publish_totals(origin(), D1, 0, bounded(totals)), Error::<Test>::UnknownSnapshot);
		Snapshots::<Test>::insert(
			D1,
			0,
			SnapshotInfo { merkle_root: [1; 32], totals_hash: sp_io::hashing::blake2_256(totals), is_final: true, published_at: 1 },
		);
		assert_noop!(
			Ledger::publish_totals(origin(), D1, 0, bounded(br#"{"no":0,"yes":3}"#)),
			Error::<Test>::TotalsMismatch
		);
		assert_ok!(Ledger::publish_totals(origin(), D1, 0, bounded(totals)));
		assert_eq!(SnapshotTotals::<Test>::get(D1, 0).unwrap().to_vec(), totals.to_vec());
		assert_noop!(Ledger::publish_totals(origin(), D1, 0, bounded(totals)), Error::<Test>::AlreadyPublished);
	});
}

#[test]
fn legacy_decisions_need_rules_before_votes_or_closing() {
	new_test_ext().execute_with(|| {
		register_legacy(D1, [9; 32]);
		assert_noop!(vote("v1", D1, [1; 32]), Error::<Test>::NoRules);
		assert_noop!(snapshot(D1, 0, b"{}", true), Error::<Test>::NoRules);
		assert_noop!(Ledger::raise_max_voters(origin(), D1, 10), Error::<Test>::NoRules);
		// Rules obey the same constraints as a new decision, and are set once.
		assert_noop!(Ledger::set_rules(origin(), D1, START + 60_000, 10), Error::<Test>::VotingTooShort);
		assert_noop!(Ledger::set_rules(origin(), D1, ENDS, 5_000), Error::<Test>::AboveElectorate);
		assert_ok!(Ledger::set_rules(origin(), D1, ENDS, 10));
		assert_noop!(Ledger::set_rules(origin(), D1, ENDS, 10), Error::<Test>::RulesExist);
		assert_ok!(vote("v1", D1, [1; 32]));
		assert_eq!(VoteLog::<Test>::get(D1), None);
		assert_noop!(snapshot(D1, 0, br#"{"yes":1}"#, true), Error::<Test>::VotingNotEnded);
		after_end();
		assert_ok!(snapshot(D1, 0, br#"{"yes":1}"#, true));
		assert_eq!(SnapshotProofs::<Test>::get(D1, 0).unwrap().vote_log, None);
	});
}

#[test]
fn decisions_need_a_real_voting_period_and_an_electorate() {
	new_test_ext().execute_with(|| {
		assert_noop!(
			Ledger::register_decision(origin(), D1, bounded(CONTENT), 21, START + 60_000, 10),
			Error::<Test>::VotingTooShort
		);
		assert_noop!(
			Ledger::register_decision(origin(), D1, bounded(CONTENT), 21, ENDS, u32::MAX),
			Error::<Test>::AboveElectorate
		);
		register_with(D1, ENDS, 1_000);
		assert_noop!(Ledger::raise_max_voters(origin(), D1, 1_001), Error::<Test>::AboveElectorate);
		// Only an identity attester publishes the electorate.
		assert_noop!(Ledger::set_electorate(origin(), attester(), 5_000), DispatchError::BadOrigin);
		assert_ok!(Ledger::set_electorate(RuntimeOrigin::signed(identity_attester()), attester(), 5_000));
		assert_ok!(Ledger::raise_max_voters(origin(), D1, 5_000));
	});
}

#[test]
fn late_votes_and_cap_changes_are_refused() {
	new_test_ext().execute_with(|| {
		register_with(D1, ENDS, 10);
		after_end();
		assert_noop!(Ledger::raise_max_voters(origin(), D1, 20), Error::<Test>::VotingEnded);
		// Votes deduced from boards become official at the end: a bounded grace period.
		assert_ok!(vote("v1", D1, [1; 32]));
		set_now(ENDS + 86_400_000 + 1);
		assert_noop!(vote("v2", D1, [2; 32]), Error::<Test>::VotingEnded);
	});
}

fn reveal(seed: &str, option: &str, salt: u8) -> Reveal<AccountId32> {
	Reveal { voter: account(&pair(seed)), option: bounded(option.as_bytes()), salt: [b'0' + salt; 64] }
}

fn vote_for(seed: &str, option: &str, salt: u8) {
	assert_ok!(vote(seed, D1, commitment_of(&D1, option.as_bytes(), &[b'0' + salt; 64])));
}

#[test]
fn the_chain_recounts_revealed_votes() {
	new_test_ext().execute_with(|| {
		register(D1);
		vote_for("v1", "no", 1);
		vote_for("v2", "no", 2);
		after_end();
		assert_noop!(Ledger::reveal_votes(origin(), D1, vec![reveal("v1", "no", 1)]), Error::<Test>::NotClosed);
		assert_ok!(snapshot(D1, 0, br#"{"no":2}"#, true));
		assert_noop!(Ledger::reveal_votes(origin(), D1, vec![reveal("v1", "yes", 1)]), Error::<Test>::RevealMismatch);
		assert_ok!(Ledger::reveal_votes(origin(), D1, vec![reveal("v1", "no", 1)]));
		assert_noop!(Ledger::reveal_votes(origin(), D1, vec![reveal("v1", "no", 1)]), Error::<Test>::AlreadyRevealed);
		assert_eq!(RecountOf::<Test>::get(D1), None);
		assert_ok!(Ledger::reveal_votes(origin(), D1, vec![reveal("v2", "no", 2)]));
		assert_eq!(RecountOf::<Test>::get(D1).map(|r| (r.matches, r.votes)), Some((true, 2)));
	});
}

#[test]
fn redistributed_totals_are_caught_by_the_recount() {
	new_test_ext().execute_with(|| {
		register(D1);
		vote_for("v1", "no", 1);
		vote_for("v2", "no", 2);
		after_end();
		// Two "no" votes published as two "yes": the sum matches, the recount does not.
		assert_ok!(snapshot(D1, 0, br#"{"yes":2}"#, true));
		assert_ok!(Ledger::reveal_votes(origin(), D1, vec![reveal("v1", "no", 1), reveal("v2", "no", 2)]));
		assert_eq!(RecountOf::<Test>::get(D1).map(|r| r.matches), Some(false));
		System::assert_last_event(Event::ResultRecounted { decision_id: D1, votes: 2, matches: false }.into());
	});
}

#[test]
fn commitment_matches_the_app_format() {
	// Same string as the relayer: "coali/commit/v1|<uuid>|<option>|<salt hex>".
	let id = [0x3f, 0x2a, 0x9c, 0x1e, 0x7b, 0x4d, 0x4e, 0x11, 0x9a, 0x2b, 0x5c, 0x6d, 0x7e, 0x8f, 0x9a, 0x0b];
	let salt = [b'a'; 64];
	let expected = sp_io::hashing::blake2_256(
		format!("coali/commit/v1|3f2a9c1e-7b4d-4e11-9a2b-5c6d7e8f9a0b|yes|{}", "a".repeat(64)).as_bytes(),
	);
	assert_eq!(commitment_of(&id, b"yes", &salt), expected);
}

#[test]
fn totals_parser_accepts_only_canonical_tallies() {
	assert_eq!(parse_totals(b"{}"), Some(0));
	assert_eq!(parse_totals(br#"{"no":1,"yes":2}"#), Some(3));
	assert_eq!(parse_totals(br#"{"option-0":10,"option-1":0}"#), Some(10));
	for bad in [
		&br#"{"yes":2,"no":1}"#[..],
		br#"{"no":1,"no":2}"#,
		br#"{"no":01}"#,
		br#"{"no":-1}"#,
		br#"{"no":1.5}"#,
		br#"{"n\"o":1}"#,
		br#"{"":1}"#,
		br#"{"no":1}x"#,
		br#"{"no":1,}"#,
		br#"{ "no":1}"#,
		b"{",
		b"",
		br#"{"no":99999999999999999999999}"#,
	] {
		assert_eq!(parse_totals(bad), None, "{}", core::str::from_utf8(bad).unwrap_or("?"));
	}
}

#[test]
fn trust_give_and_revoke_with_nonces() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("Rep"));
		let (truster, sig0) = signed_trust("Citizen", &trusted, 21, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Give, 0, sig0.clone()));
		assert!(TrustEdges::<Test>::contains_key((truster.clone(), trusted.clone(), 21)));
		assert_eq!(TrustNonces::<Test>::get(&truster), 1);

		assert_noop!(
			Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Give, 0, sig0),
			Error::<Test>::BadTrustNonce
		);

		let (_, sig1) = signed_trust("Citizen", &trusted, 21, TrustAction::Give, 1);
		assert_noop!(
			Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Give, 1, sig1),
			Error::<Test>::AlreadyTrusted
		);

		hour_later();
		let (_, sig1r) = signed_trust("Citizen", &trusted, 21, TrustAction::Revoke, 1);
		assert_ok!(Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Revoke, 1, sig1r));
		assert!(!TrustEdges::<Test>::contains_key((truster.clone(), trusted.clone(), 21)));

		let (_, sig2) = signed_trust("Citizen", &trusted, 21, TrustAction::Revoke, 2);
		assert_noop!(
			Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Revoke, 2, sig2),
			Error::<Test>::TrustNotFound
		);
	});
}

#[test]
fn trust_rejects_bad_signature_and_self_trust() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("Rep"));
		let (truster, sig) = signed_trust("Citizen", &trusted, 21, TrustAction::Give, 0);
		assert_noop!(
			Ledger::record_trust(origin(), truster.clone(), trusted, 5, TrustAction::Give, 0, sig),
			Error::<Test>::BadTrusterSignature
		);
		let (_, self_sig) = signed_trust("Citizen", &truster, 21, TrustAction::Give, 0);
		assert_noop!(
			Ledger::record_trust(origin(), truster.clone(), truster, 21, TrustAction::Give, 0, self_sig),
			Error::<Test>::SelfTrust
		);
	});
}

#[test]
fn trust_received_counts_distinct_trusters() {
	new_test_ext().execute_with(|| {
		use crate::TrustScore;
		let rep = account(&pair("Rep"));
		let give = |seed: &str, category: u32, action: TrustAction, nonce: u32| {
			hour_later();
			let (truster, sig) = signed_trust(seed, &rep, category, action, nonce);
			assert_ok!(Ledger::record_trust(origin(), truster, rep.clone(), category, action, nonce, sig));
		};
		give("a", 1, TrustAction::Give, 0);
		give("a", 2, TrustAction::Give, 1);
		assert_eq!(Ledger::trust_received(&rep), 1);
		assert_eq!(Ledger::trusted_by(&account(&pair("a"))), vec![rep.clone()]);
		give("b", 1, TrustAction::Give, 0);
		assert_eq!(Ledger::trust_received(&rep), 2);
		assert_eq!(Ledger::trusters_of(&rep).len(), 2);
		give("a", 1, TrustAction::Revoke, 2);
		assert_eq!(Ledger::trust_received(&rep), 2);
		give("a", 2, TrustAction::Revoke, 3);
		assert_eq!(Ledger::trust_received(&rep), 1);
		assert!(Ledger::trusted_by(&account(&pair("a"))).is_empty());
	});
}

fn seed_categories() {
	use frame_support::traits::UncheckedOnRuntimeUpgrade;
	crate::migrations::InnerMigrateV1ToV2::<Test>::on_runtime_upgrade();
}

/// Moves chain time past the one-change-per-edge hour.
fn hour_later() {
	set_now(Now::get().saturating_add(TrustChangePeriod::get()).saturating_add(1));
}

/// `truster` gives (or revokes) trust to `trusted` in `category`, through `app`.
fn trust_via(app: &AccountId32, truster: &str, trusted: &AccountId32, category: u32, action: TrustAction) {
	hour_later();
	let nonce = TrustNonces::<Test>::get(account(&pair(truster)));
	let (who, sig) = signed_trust(truster, trusted, category, action, nonce);
	assert_ok!(Ledger::record_trust(RuntimeOrigin::signed(app.clone()), who, trusted.clone(), category, action, nonce, sig));
}

const ECONOMY: u32 = 1;
const EDUCATION: u32 = 3;
const JUSTICE: u32 = 5;
const POLITICS: u32 = 22;
const PRIME_MINISTER: u32 = 24;

#[test]
fn trust_is_counted_per_domain_and_in_all() {
	new_test_ext().execute_with(|| {
		use crate::TrustScore;
		seed_categories();
		let rep = account(&pair("Rep"));
		// 3 people trust Rep in economy, 5 in education; the 3 are among the 5.
		for i in 0..5 {
			let who = format!("p{i}");
			trust_via(&attester(), &who, &rep, EDUCATION, TrustAction::Give);
			if i < 3 {
				trust_via(&attester(), &who, &rep, ECONOMY, TrustAction::Give);
			}
		}
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, ECONOMY), 3);
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, EDUCATION), 5);
		assert_eq!(Ledger::trust_received(&rep), 5);
		assert_eq!(CategoryUse::<Test>::get(ECONOMY), 3);

		// A domain counts across apps: the same person through another app is not counted twice
		// (the edge exists), a new person is.
		let other = second_attester();
		trust_via(&other, "p9", &rep, ECONOMY, TrustAction::Give);
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, ECONOMY), 4);

		trust_via(&attester(), "p0", &rep, ECONOMY, TrustAction::Revoke);
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, ECONOMY), 3);
		assert_eq!(Ledger::trust_received(&rep), 6);
		for i in 1..3 {
			trust_via(&attester(), &format!("p{i}"), &rep, ECONOMY, TrustAction::Revoke);
		}
		trust_via(&other, "p9", &rep, ECONOMY, TrustAction::Revoke);
		assert!(!TrustReceivedIn::<Test>::contains_key(&rep, ECONOMY));
		assert!(!CategoryUse::<Test>::contains_key(ECONOMY));
	});
}

#[test]
fn trust_in_a_position_is_counted_per_app() {
	new_test_ext().execute_with(|| {
		seed_categories();
		let rep = account(&pair("Rep"));
		let israel = attester();
		let france = second_attester();
		trust_via(&israel, "a", &rep, PRIME_MINISTER, TrustAction::Give);
		trust_via(&israel, "b", &rep, PRIME_MINISTER, TrustAction::Give);
		trust_via(&france, "c", &rep, PRIME_MINISTER, TrustAction::Give);
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &israel, PRIME_MINISTER)), 2);
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &france, PRIME_MINISTER)), 1);
		// Not a domain count, not the domain of the position either.
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, PRIME_MINISTER), 0);
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, POLITICS), 0);

		// Revoked through another app, the trust leaves the count of the app that recorded it.
		trust_via(&france, "a", &rep, PRIME_MINISTER, TrustAction::Revoke);
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &israel, PRIME_MINISTER)), 1);
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &france, PRIME_MINISTER)), 1);
		assert!(!TrustEdgeApp::<Test>::contains_key((account(&pair("a")), &rep, PRIME_MINISTER)));
	});
}

#[test]
fn the_admin_keeps_the_category_registry() {
	new_test_ext().execute_with(|| {
		seed_categories();
		let key = |k: &[u8]| BoundedVec::truncate_from(k.to_vec());
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).map(|c| (c.kind, c.domain)), Some((CategoryKind::Position, Some(POLITICS))));
		assert_eq!(Categories::<Test>::get(JUSTICE).map(|c| c.kind), Some(CategoryKind::Domain));
		assert_eq!(
			Categories::<Test>::iter().count(),
			DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len()
		);
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).unwrap().country, Some(*b"IL"));
		assert_eq!(
			CategoryByKey::<Test>::get((
				CategoryKind::Position,
				key(b"prime_minister"),
				Some(*b"IL")
			)),
			Some(PRIME_MINISTER)
		);
		assert_eq!(
			CategoryByKey::<Test>::get((CategoryKind::Domain, key(b"economy"), None::<Country>)),
			Some(ECONOMY)
		);

		assert_noop!(
			Ledger::set_category(origin(), 90_000, CategoryKind::Domain, None, key(b"defense"), None),
			DispatchError::BadOrigin
		);
		let root = || RuntimeOrigin::root();
		assert_noop!(Ledger::set_category(root(), 90_000, CategoryKind::Position, None, key(b"mayor"), Some(*b"IL")), Error::<Test>::BadDomain);
		assert_noop!(
			Ledger::set_category(root(), 90_000, CategoryKind::Position, Some(PRIME_MINISTER), key(b"mayor"), Some(*b"IL")),
			Error::<Test>::BadDomain
		);
		assert_noop!(Ledger::set_category(root(), 90_000, CategoryKind::Domain, Some(POLITICS), key(b"mayor"), None), Error::<Test>::BadDomain);
		assert_noop!(
			Ledger::set_category(root(), 90_000, CategoryKind::Position, Some(POLITICS), key(b"mayor"), None),
			Error::<Test>::CountryRequired
		);
		assert_noop!(
			Ledger::set_category(root(), 90_000, CategoryKind::Domain, None, key(b"defense"), Some(*b"IL")),
			Error::<Test>::CountryOnDomain
		);
		assert_noop!(
			Ledger::set_category(root(), 90_000, CategoryKind::Position, Some(POLITICS), key(b"mayor"), Some(*b"il")),
			Error::<Test>::BadCountry
		);
		assert_ok!(Ledger::set_category(root(), 90_000, CategoryKind::Position, Some(POLITICS), key(b"mayor"), Some(*b"IL")));
		assert_eq!(Categories::<Test>::get(90_000).unwrap().country, Some(*b"IL"));
		assert_noop!(
			Ledger::set_category(root(), 90_001, CategoryKind::Position, Some(POLITICS), key(b"mayor"), Some(*b"IL")),
			Error::<Test>::DuplicateCategory
		);
		assert_ok!(Ledger::set_category(root(), 90_002, CategoryKind::Position, Some(POLITICS), key(b"mayor"), Some(*b"FR")));
		assert_eq!(Categories::<Test>::get(90_002).unwrap().country, Some(*b"FR"));
		assert_noop!(
			Ledger::set_category(root(), 90_003, CategoryKind::Domain, None, key(b"economy"), None),
			Error::<Test>::DuplicateCategory
		);

		// A category in use keeps its kind (its counts would be wrong), but can be renamed.
		let rep = account(&pair("Rep"));
		trust_via(&attester(), "a", &rep, ECONOMY, TrustAction::Give);
		assert_noop!(
			Ledger::set_category(root(), ECONOMY, CategoryKind::Position, Some(POLITICS), key(b"economy"), Some(*b"IL")),
			Error::<Test>::CategoryInUse
		);
		assert_ok!(Ledger::set_category(root(), ECONOMY, CategoryKind::Domain, None, key(b"economics"), None));
		assert_eq!(CategoryByKey::<Test>::get((CategoryKind::Domain, key(b"economy"), None::<Country>)), None);
		assert_eq!(
			CategoryByKey::<Test>::get((CategoryKind::Domain, key(b"economics"), None::<Country>)),
			Some(ECONOMY)
		);
	});
}

#[test]
fn migration_counts_existing_trusts_and_keeps_the_registry() {
	new_test_ext().execute_with(|| {
		use frame_support::traits::{GetStorageVersion, OnRuntimeUpgrade, StorageVersion};
		let rep = account(&pair("Rep"));
		trust_via(&attester(), "a", &rep, ECONOMY, TrustAction::Give);
		trust_via(&attester(), "b", &rep, ECONOMY, TrustAction::Give);
		trust_via(&attester(), "a", &rep, PRIME_MINISTER, TrustAction::Give);
		// Back to the runtime 206 layout: edges only, no registry and no counts.
		let _ = TrustReceivedIn::<Test>::clear(u32::MAX, None);
		let _ = TrustReceivedFor::<Test>::clear(u32::MAX, None);
		let _ = TrustEdgeApp::<Test>::clear(u32::MAX, None);
		let _ = CategoryUse::<Test>::clear(u32::MAX, None);
		let _ = Categories::<Test>::clear(u32::MAX, None);
		Categories::<Test>::insert(ECONOMY, CategoryInfo { kind: CategoryKind::Domain, domain: None, key: BoundedVec::truncate_from(b"economics".to_vec()), country: None });
		StorageVersion::new(1).put::<Ledger>();

		crate::migrations::MigrateV1ToV2::<Test>::on_runtime_upgrade();
		crate::migrations::MigrateV2ToV3::<Test>::on_runtime_upgrade();

		assert_eq!(Ledger::on_chain_storage_version(), 3);
		assert_eq!(Categories::<Test>::get(ECONOMY).unwrap().key.to_vec(), b"economics".to_vec());
		assert_eq!(Categories::<Test>::get(ECONOMY).unwrap().country, None);
		assert_eq!(Categories::<Test>::iter().count(), DEFAULT_CATEGORIES.len());
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, ECONOMY), 2);
		// One attester: the position trust is that app's.
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &attester(), PRIME_MINISTER)), 1);
		assert_eq!(CategoryUse::<Test>::get(PRIME_MINISTER), 1);
		trust_via(&attester(), "a", &rep, PRIME_MINISTER, TrustAction::Revoke);
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &attester(), PRIME_MINISTER)), 0);
		// Run again: nothing changes.
		crate::migrations::MigrateV1ToV2::<Test>::on_runtime_upgrade();
		crate::migrations::MigrateV2ToV3::<Test>::on_runtime_upgrade();
		assert_eq!(TrustReceivedIn::<Test>::get(&rep, ECONOMY), 2);
	});
}

#[test]
fn migration_adds_country_slot_and_keeps_votes_and_trusts() {
	new_test_ext().execute_with(|| {
		use codec::Encode;
		use frame_support::traits::{GetStorageVersion, OnRuntimeUpgrade, StorageVersion};
		seed_categories();
		register(D1);
		let voter = account(&pair("voter"));
		let (sig_who, sig) = signed_vote("voter", D1, [7; 32], VoteKind::Direct);
		assert_eq!(sig_who, voter);
		assert_ok!(Ledger::record_vote(origin(), D1, voter.clone(), [7; 32], VoteKind::Direct, sig));
		let rep = account(&pair("Rep"));
		trust_via(&attester(), "a", &rep, PRIME_MINISTER, TrustAction::Give);

		// Rewrite the registry in the v2 layout (no country field), as on runtime 213/214.
		for (id, info) in Categories::<Test>::iter() {
			let old = crate::migrations::CategoryInfoV2 {
				kind: info.kind,
				domain: info.domain,
				key: info.key,
			};
			frame_support::storage::unhashed::put_raw(
				&Categories::<Test>::hashed_key_for(id),
				&old.encode(),
			);
		}
		StorageVersion::new(2).put::<Ledger>();

		crate::migrations::MigrateV2ToV3::<Test>::on_runtime_upgrade();

		assert_eq!(Ledger::on_chain_storage_version(), 3);
		let pm = Categories::<Test>::get(PRIME_MINISTER).unwrap();
		assert_eq!(pm.kind, CategoryKind::Position);
		assert_eq!(pm.domain, Some(POLITICS));
		assert_eq!(pm.key.to_vec(), b"prime_minister".to_vec());
		assert_eq!(pm.country, None);
		assert_eq!(Categories::<Test>::get(ECONOMY).unwrap().kind, CategoryKind::Domain);
		assert!(Votes::<Test>::contains_key(D1, &voter));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert!(TrustEdges::<Test>::contains_key((account(&pair("a")), &rep, PRIME_MINISTER)));
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &attester(), PRIME_MINISTER)), 1);

		// Run again: nothing changes.
		crate::migrations::MigrateV2ToV3::<Test>::on_runtime_upgrade();
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).unwrap().country, None);
	});
}

#[test]
fn migration_sets_israel_on_original_posts_and_leaves_the_catalog_for_later() {
	new_test_ext().execute_with(|| {
		use frame_support::traits::{GetStorageVersion, OnRuntimeUpgrade, StorageVersion};
		seed_categories();
		register(D1);
		let voter = account(&pair("voter"));
		let (sig_who, sig) = signed_vote("voter", D1, [7; 32], VoteKind::Direct);
		assert_eq!(sig_who, voter);
		assert_ok!(Ledger::record_vote(origin(), D1, voter.clone(), [7; 32], VoteKind::Direct, sig));
		let rep = account(&pair("Rep"));
		trust_via(&attester(), "a", &rep, PRIME_MINISTER, TrustAction::Give);

		// Runtime 215: original 36 categories, positions with no country, no catalog yet.
		let _ = Categories::<Test>::clear(u32::MAX, None);
		for (id, key, domain) in DEFAULT_CATEGORIES {
			let kind = if domain.is_some() { CategoryKind::Position } else { CategoryKind::Domain };
			Categories::<Test>::insert(
				id,
				CategoryInfo {
					kind,
					domain: *domain,
					key: BoundedVec::truncate_from(key.to_vec()),
					country: None,
				},
			);
		}
		StorageVersion::new(3).put::<Ledger>();

		crate::migrations::MigrateV3ToV4::<Test>::on_runtime_upgrade();

		assert_eq!(Ledger::on_chain_storage_version(), 4);
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).unwrap().country, Some(*b"IL"));
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).unwrap().key.to_vec(), b"prime_minister".to_vec());
		assert_eq!(Categories::<Test>::get(36).unwrap().key.to_vec(), b"army_spokesperson".to_vec());
		assert_eq!(Categories::<Test>::get(ECONOMY).unwrap().country, None);
		assert_eq!(Categories::<Test>::get(ECONOMY).unwrap().key.to_vec(), b"economy".to_vec());
		assert_eq!(Categories::<Test>::iter().count(), DEFAULT_CATEGORIES.len());
		assert!(Categories::<Test>::get(CATALOG_POSITIONS[0].0).is_none());
		assert!(Votes::<Test>::contains_key(D1, &voter));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(Decisions::<Test>::get(D1).unwrap().category, 21);
		assert!(Categories::<Test>::contains_key(21));
		assert_eq!(TrustReceivedFor::<Test>::get((&rep, &attester(), PRIME_MINISTER)), 1);
		assert_eq!(
			CategoryByKey::<Test>::get((
				CategoryKind::Position,
				BoundedVec::truncate_from(b"prime_minister".to_vec()),
				Some(*b"IL")
			)),
			Some(PRIME_MINISTER)
		);
		assert_eq!(CategoryByKey::<Test>::iter().count(), DEFAULT_CATEGORIES.len());

		crate::migrations::MigrateV3ToV4::<Test>::on_runtime_upgrade();
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(Categories::<Test>::iter().count(), DEFAULT_CATEGORIES.len());
		assert_eq!(Categories::<Test>::get(PRIME_MINISTER).unwrap().country, Some(*b"IL"));

		assert_ok!(Ledger::seed_catalog_batch(RuntimeOrigin::root(), 200));
		assert_eq!(Categories::<Test>::iter().count(), DEFAULT_CATEGORIES.len() + 200);
		while Categories::<Test>::iter().count() < DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len() {
			assert_ok!(Ledger::seed_catalog_batch(RuntimeOrigin::root(), 500));
		}
		assert_eq!(
			Categories::<Test>::iter().count(),
			DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len()
		);
		let (id, key, domain, country) = CATALOG_POSITIONS[0];
		let added = Categories::<Test>::get(id).unwrap();
		assert_eq!(added.key.to_vec(), key.to_vec());
		assert_eq!(added.domain, Some(domain));
		assert_eq!(added.country, Some(country));
		assert_eq!(
			CategoryByKey::<Test>::iter().count(),
			DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len()
		);
	});
}

#[test]
fn migration_skips_a_position_already_present_by_key_and_country() {
	new_test_ext().execute_with(|| {
		use frame_support::traits::{OnRuntimeUpgrade, StorageVersion};
		let _ = Categories::<Test>::clear(u32::MAX, None);
		for (id, key, domain) in DEFAULT_CATEGORIES {
			let kind = if domain.is_some() { CategoryKind::Position } else { CategoryKind::Domain };
			Categories::<Test>::insert(
				id,
				CategoryInfo {
					kind,
					domain: *domain,
					key: BoundedVec::truncate_from(key.to_vec()),
					country: None,
				},
			);
		}
		// Same office as catalog id 37, already stored under another id.
		Categories::<Test>::insert(
			90_000,
			CategoryInfo {
				kind: CategoryKind::Position,
				domain: Some(22),
				key: BoundedVec::truncate_from(b"knesset_member".to_vec()),
				country: Some(*b"IL"),
			},
		);
		StorageVersion::new(3).put::<Ledger>();

		crate::migrations::MigrateV3ToV4::<Test>::on_runtime_upgrade();
		assert!(Categories::<Test>::get(37).is_none());

		while Categories::<Test>::iter().count() < DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len() {
			assert_ok!(Ledger::seed_catalog_batch(RuntimeOrigin::root(), 500));
		}

		assert!(Categories::<Test>::get(37).is_none());
		assert_eq!(Categories::<Test>::get(90_000).unwrap().key.to_vec(), b"knesset_member".to_vec());
		assert_eq!(
			CategoryByKey::<Test>::get((
				CategoryKind::Position,
				BoundedVec::truncate_from(b"knesset_member".to_vec()),
				Some(*b"IL")
			)),
			Some(90_000)
		);
		assert_eq!(
			Categories::<Test>::iter().count(),
			DEFAULT_CATEGORIES.len() + CATALOG_POSITIONS.len()
		);
	});
}

#[test]
fn trust_needs_a_registered_category_but_old_ones_can_be_revoked() {
	new_test_ext().execute_with(|| {
		let rep = account(&pair("Rep"));
		let nonce = TrustNonces::<Test>::get(account(&pair("a")));
		let (who, sig) = signed_trust("a", &rep, 90_000, TrustAction::Give, nonce);
		assert_noop!(
			Ledger::record_trust(origin(), who.clone(), rep.clone(), 90_000, TrustAction::Give, nonce, sig),
			Error::<Test>::UnknownCategory
		);
		// A trust recorded in an unregistered id before runtime 208 (counted like a domain) is revoked as usual.
		TrustEdges::<Test>::insert((who.clone(), rep.clone(), 90_000u32), 1u64);
		TrustReceivedIn::<Test>::insert(&rep, 90_000u32, 1u32);
		CategoryUse::<Test>::insert(90_000u32, 1u32);
		trust_via(&attester(), "a", &rep, 90_000, TrustAction::Revoke);
		assert!(!TrustReceivedIn::<Test>::contains_key(&rep, 90_000u32));
		assert!(!CategoryUse::<Test>::contains_key(90_000u32));
	});
}

#[test]
fn votes_use_the_reserved_lane_and_trusts_stay_normal() {
	use frame_support::dispatch::{DispatchClass, GetDispatchInfo};
	use sp_core::sr25519;
	let sig = UserProof::Classic(MultiSignature::Sr25519(sr25519::Signature::from_raw([1u8; 64])));
	let who = attester();
	assert_eq!(
		crate::Call::<Test>::record_vote {
			decision_id: D1,
			voter: who.clone(),
			commitment: [0; 32],
			kind: VoteKind::Direct,
			voter_signature: sig.clone(),
		}
		.get_dispatch_info()
		.class,
		DispatchClass::Operational
	);
	assert_eq!(
		crate::Call::<Test>::publish_snapshot {
			decision_id: D1,
			seq: 0,
			merkle_root: [0; 32],
			totals: bounded::<crate::MaxTotalsLen>(b"{}"),
			is_final: false,
		}
		.get_dispatch_info()
		.class,
		DispatchClass::Operational
	);
	assert_eq!(
		crate::Call::<Test>::reveal_votes { decision_id: D1, reveals: vec![] }.get_dispatch_info().class,
		DispatchClass::Operational
	);
	assert_eq!(
		crate::Call::<Test>::record_trust {
			truster: who.clone(),
			trusted: who,
			category: 1,
			action: TrustAction::Give,
			nonce: 0,
			truster_signature: sig,
		}
		.get_dispatch_info()
		.class,
		DispatchClass::Normal
	);
}

#[test]
fn one_edge_changes_once_per_hour_and_a_block_holds_thirty_two() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("Rep"));
		let (truster, sig0) = signed_trust("Citizen", &trusted, 21, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Give, 0, sig0));
		let (_, sig1) = signed_trust("Citizen", &trusted, 21, TrustAction::Revoke, 1);
		assert_noop!(
			Ledger::record_trust(origin(), truster.clone(), trusted.clone(), 21, TrustAction::Revoke, 1, sig1.clone()),
			Error::<Test>::TooSoon
		);
		hour_later();
		assert_ok!(Ledger::record_trust(origin(), truster, trusted.clone(), 21, TrustAction::Revoke, 1, sig1));

		System::set_block_number(2);
		MaxTrustsPerBlock::set(2);
		let (a, sa) = signed_trust("a", &trusted, 1, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), a, trusted.clone(), 1, TrustAction::Give, 0, sa));
		let (b, sb) = signed_trust("b", &trusted, 1, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), b, trusted.clone(), 1, TrustAction::Give, 0, sb));
		let (c, sc) = signed_trust("c", &trusted, 1, TrustAction::Give, 0);
		assert_noop!(
			Ledger::record_trust(origin(), c, trusted, 1, TrustAction::Give, 0, sc),
			Error::<Test>::QuotaExceeded
		);
		MaxTrustsPerBlock::set(32);
	});
}

#[test]
fn hybrid_vote_and_trust_accept_valid_proofs() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, proof, _) = hybrid_vote("hv1", D1, [9; 32], VoteKind::Direct);
		assert_ok!(Ledger::record_vote(origin(), D1, voter.clone(), [9; 32], VoteKind::Direct, proof));
		assert!(Votes::<Test>::contains_key(D1, &voter));

		let trusted = account(&pair("TrustedH"));
		let (truster, proof) = hybrid_trust("CitizenH", &trusted, 21, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Give, 0, proof));
	});
}

#[test]
fn hybrid_vote_rejects_bad_mldsa_or_sr25519_or_swapped_pk() {
	new_test_ext().execute_with(|| {
		register(D1);
		let commitment = [9; 32];
		let (voter, mut proof, _) = hybrid_vote("hv2", D1, commitment, VoteKind::Direct);
		if let UserProof::Hybrid { mldsa_sig, .. } = &mut proof {
			mldsa_sig.as_mut()[0] ^= 1;
		}
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter.clone(), commitment, VoteKind::Direct, proof),
			Error::<Test>::BadVoterSignature
		);

		let (voter, mut proof, _) = hybrid_vote("hv3", D1, commitment, VoteKind::Direct);
		if let UserProof::Hybrid { classic, .. } = &mut proof {
			*classic = MultiSignature::Sr25519(sp_core::sr25519::Signature::from_raw([2u8; 64]));
		}
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter.clone(), commitment, VoteKind::Direct, proof),
			Error::<Test>::BadVoterSignature
		);

		// Replace mldsa_pk without resigning → sr25519 binding (hash of pk) fails.
		let (voter, mut proof, _) = hybrid_vote("hv4", D1, commitment, VoteKind::Direct);
		let (other_pk, _) = mldsa_keypair();
		if let UserProof::Hybrid { mldsa_pk, .. } = &mut proof {
			*mldsa_pk = other_pk.into_bytes().to_vec().try_into().expect("pk len");
		}
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter, commitment, VoteKind::Direct, proof),
			Error::<Test>::BadVoterSignature
		);
	});
}

#[test]
fn classic_refused_when_hybrid_required_hybrid_still_ok_and_double_vote_blocked() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert!(!HybridRequired::<Test>::get());
		assert_ok!(Ledger::set_hybrid_required(RuntimeOrigin::root(), true));
		assert!(HybridRequired::<Test>::get());

		let (voter, classic) = signed_vote("classic1", D1, [1; 32], VoteKind::Direct);
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter, [1; 32], VoteKind::Direct, classic),
			Error::<Test>::HybridRequired
		);

		let (voter, proof, _) = hybrid_vote("hyb1", D1, [2; 32], VoteKind::Direct);
		assert_ok!(Ledger::record_vote(origin(), D1, voter.clone(), [2; 32], VoteKind::Direct, proof));

		let (_, proof2, _) = hybrid_vote("hyb1", D1, [3; 32], VoteKind::Direct);
		assert_noop!(
			Ledger::record_vote(origin(), D1, voter, [3; 32], VoteKind::Direct, proof2),
			Error::<Test>::AlreadyVoted
		);

		let trusted = account(&pair("TReq"));
		let (truster, classic_t) = signed_trust("CitizenReq", &trusted, 21, TrustAction::Give, 0);
		assert_noop!(
			Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Give, 0, classic_t),
			Error::<Test>::HybridRequired
		);
	});
}

#[test]
fn hybrid_trust_rejects_bad_mldsa() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("TrustedBad"));
		let (truster, mut proof) = hybrid_trust("CitizenBad", &trusted, 21, TrustAction::Give, 0);
		if let UserProof::Hybrid { mldsa_sig, .. } = &mut proof {
			mldsa_sig.as_mut()[10] ^= 0xff;
		}
		assert_noop!(
			Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Give, 0, proof),
			Error::<Test>::BadTrusterSignature
		);
	});
}

fn signed_vote_ticket(
	decision: [u8; 16],
	voter: &AccountId32,
	nullifier: [u8; 32],
	level: u8,
	counts_as_national: bool,
) -> CertifiedVoteTicket<AccountId32, MultiSignature> {
	let issuer = ticket_issuer_pair();
	let mut ticket = CertifiedVoteTicket {
		nullifier,
		level,
		over_18: true,
		attester: ticket_issuer(),
		counts_as_national,
		gateway_id: 1,
		nonce: crate::CertifiedVoteTicketNonces::<Test>::get(voter),
		expires_at: START + 3_600_000,
		signature: UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&[0u8; 1]))),
	};
	let payload = Ledger::certified_vote_ticket_payload(&decision, voter, &ticket);
	ticket.signature = UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&payload)));
	ticket
}

fn signed_trust_ticket(
	truster: &AccountId32,
	trusted: &AccountId32,
	category: u32,
	nullifier: [u8; 32],
	level: u8,
	nonce: u32,
) -> CertifiedTrustTicket<AccountId32, MultiSignature> {
	let issuer = ticket_issuer_pair();
	let mut ticket = CertifiedTrustTicket {
		nullifier,
		level,
		over_18: true,
		attester: ticket_issuer(),
		gateway_id: 1,
		nonce,
		expires_at: START + 3_600_000,
		signature: UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&[0u8; 1]))),
	};
	let payload = Ledger::certified_trust_ticket_payload(truster, trusted, category, &ticket);
	ticket.signature = UserProof::Classic(MultiSignature::Sr25519(issuer.sign(&payload)));
	ticket
}

#[test]
fn uncertified_vote_enters_only_the_uncertified_count() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_ok!(vote("uncert1", D1, [7; 32]));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 0);
	});
}

#[test]
fn certified_ticket_expires_and_nonce_cannot_replay() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, sig) = signed_vote("ttl1", D1, [7; 32], VoteKind::Direct);
		let mut ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		ticket.expires_at = START + 86_400_000 + 1;
		let payload = Ledger::certified_vote_ticket_payload(&D1, &voter, &ticket);
		ticket.signature = UserProof::Classic(MultiSignature::Sr25519(ticket_issuer_pair().sign(&payload)));
		assert_noop!(
			Ledger::record_certified_vote(
				origin(),
				D1,
				voter.clone(),
				[7; 32],
				VoteKind::Direct,
				sig.clone(),
				ticket
			),
			Error::<Test>::BadTicketExpiry
		);
		let ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		assert_ok!(Ledger::record_certified_vote(
			origin(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig,
			ticket.clone()
		));
		let d2 = [2; 16];
		register(d2);
		let (voter2, sig2) = signed_vote("ttl1", d2, [8; 32], VoteKind::Direct);
		assert_eq!(voter2, voter);
		let mut replay = ticket;
		replay.nullifier = [1; 32];
		let payload = Ledger::certified_vote_ticket_payload(&d2, &voter, &replay);
		replay.signature = UserProof::Classic(MultiSignature::Sr25519(ticket_issuer_pair().sign(&payload)));
		assert_noop!(
			Ledger::record_certified_vote(origin(), d2, voter, [8; 32], VoteKind::Direct, sig2, replay),
			Error::<Test>::BadTicketNonce
		);
	});
}

#[test]
fn certified_vote_counts_only_as_certified_and_refuses_the_same_nullifier() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, sig) = signed_vote("cert1", D1, [7; 32], VoteKind::Direct);
		let ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		assert_ok!(Ledger::record_certified_vote(
			origin(),
			D1,
			voter.clone(),
			[7; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 1);
		assert!(CertifiedVotes::<Test>::contains_key(D1, &voter));
		assert!(VoteNullifiers::<Test>::contains_key(D1, [9; 32]));

		let (other, sig2) = signed_vote("cert2", D1, [8; 32], VoteKind::Direct);
		let ticket2 = signed_vote_ticket(D1, &other, [9; 32], 3, false);
		assert_noop!(
			Ledger::record_certified_vote(
				origin(),
				D1,
				other,
				[8; 32],
				VoteKind::Direct,
				sig2,
				ticket2
			),
			Error::<Test>::NullifierUsed
		);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 1);
	});
}

#[test]
fn certified_and_uncertified_votes_stay_in_separate_counts() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_ok!(vote("mix-u", D1, [1; 32]));
		let (voter, sig) = signed_vote("mix-c", D1, [2; 32], VoteKind::Direct);
		let ticket = signed_vote_ticket(D1, &voter, [3; 32], 2, false);
		assert_ok!(Ledger::record_certified_vote(
			origin(),
			D1,
			voter,
			[2; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(VoteCount::<Test>::get(D1), 2);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 1);
	});
}

#[test]
fn uncertified_trust_is_not_forced_to_zero() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("TrustedU"));
		let (truster, sig) = signed_trust("CitizenU", &trusted, 21, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Give, 0, sig));
		assert_eq!(UncertifiedCategoryUse::<Test>::get(21), 1);
		assert_eq!(CertifiedCategoryUse::<Test>::get(21), 0);
	});
}

#[test]
fn certified_trust_counts_only_as_certified_and_refuses_the_same_nullifier() {
	new_test_ext().execute_with(|| {
		let trusted = account(&pair("TrustedC"));
		let (truster, sig) = signed_trust("CitizenC", &trusted, 21, TrustAction::Give, 0);
		let ticket = signed_trust_ticket(&truster, &trusted, 21, [4; 32], 3, 0);
		assert_ok!(Ledger::record_certified_trust(
			origin(),
			truster.clone(),
			trusted.clone(),
			21,
			TrustAction::Give,
			0,
			sig,
			Some(ticket)
		));
		assert_eq!(CertifiedCategoryUse::<Test>::get(21), 1);
		assert_eq!(UncertifiedCategoryUse::<Test>::get(21), 0);

		let (other, sig2) = signed_trust("CitizenC2", &trusted, 21, TrustAction::Give, 0);
		let ticket2 = signed_trust_ticket(&other, &trusted, 21, [4; 32], 3, 0);
		assert_noop!(
			Ledger::record_certified_trust(
				origin(),
				other,
				trusted,
				21,
				TrustAction::Give,
				0,
				sig2,
				Some(ticket2)
			),
			Error::<Test>::NullifierUsed
		);
		assert_eq!(CertifiedCategoryUse::<Test>::get(21), 1);
		assert_eq!(UncertifiedCategoryUse::<Test>::get(21), 0);
	});
}

#[test]
fn end_date_changes_until_the_first_vote_then_locks() {
	new_test_ext().execute_with(|| {
		register(D1);
		let later = ENDS + 3_600_000;
		assert_ok!(Ledger::change_ends_at(origin(), D1, later));
		assert_eq!(
			DecisionRulesOf::<Test>::get(D1),
			Some(DecisionRules { ends_at: Some(later), max_voters: 1_000, min_kyc_level: None, require_three_v: false })
		);
		assert_ok!(vote("end1", D1, [1; 32]));
		assert_noop!(Ledger::change_ends_at(origin(), D1, later + 3_600_000), Error::<Test>::EndDateLocked);
		assert_eq!(
			DecisionRulesOf::<Test>::get(D1),
			Some(DecisionRules { ends_at: Some(later), max_voters: 1_000, min_kyc_level: None, require_three_v: false })
		);
	});
}

#[test]
fn migration_puts_existing_votes_and_trusts_in_the_uncertified_count() {
	new_test_ext().execute_with(|| {
		use frame_support::traits::{GetStorageVersion, OnRuntimeUpgrade, StorageVersion};
		register(D1);
		assert_ok!(vote("mig-u", D1, [7; 32]));
		let trusted = account(&pair("MigRep"));
		let (truster, sig) = signed_trust("MigCitizen", &trusted, 21, TrustAction::Give, 0);
		assert_ok!(Ledger::record_trust(origin(), truster, trusted, 21, TrustAction::Give, 0, sig));
		UncertifiedVoteCount::<Test>::remove(D1);
		UncertifiedCategoryUse::<Test>::remove(21);
		StorageVersion::new(4).put::<Ledger>();

		crate::migrations::MigrateV4ToV5::<Test>::on_runtime_upgrade();

		assert_eq!(Ledger::on_chain_storage_version(), 5);
		crate::migrations::MigrateV5ToV6::<Test>::on_runtime_upgrade();
		assert_eq!(Ledger::on_chain_storage_version(), 6);
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 0);
		assert_eq!(UncertifiedCategoryUse::<Test>::get(21), 1);
		assert_eq!(CertifiedCategoryUse::<Test>::get(21), 0);
	});
}

#[test]
fn set_rules_still_writes_legacy_rules_only_once() {
	new_test_ext().execute_with(|| {
		register_legacy(D1, [0; 32]);
		assert_ok!(Ledger::set_rules(origin(), D1, ENDS, 10));
		assert_noop!(Ledger::set_rules(origin(), D1, ENDS, 10), Error::<Test>::RulesExist);
		assert_ok!(Ledger::change_ends_at(origin(), D1, ENDS + 3_600_000));
	});
}

#[test]
fn attack_vote_without_ticket_counts_and_stays_out_of_three_v() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_ok!(vote("plain-3v", D1, [7; 32]));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 0);
	});
}

#[test]
fn attack_unsigned_app_vote_is_accepted_and_third_v_is_grey() {
	new_test_ext().execute_with(|| {
		register(D1);
		let voter = account(&pair("app-voter"));
		assert_ok!(Ledger::record_vote_by_app(origin(), D1, voter.clone(), [7; 32], VoteKind::Direct));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 0);
		let d2 = [2; 16];
		register(d2);
		let ticket = signed_vote_ticket(d2, &voter, [9; 32], 3, false);
		assert_ok!(Ledger::record_certified_vote_by_app(
			origin(),
			d2,
			voter.clone(),
			[8; 32],
			VoteKind::Direct,
			ticket
		));
		assert_eq!(VoteCount::<Test>::get(d2), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(d2), 0);
		let rec = CertifiedVotes::<Test>::get(d2, &voter).unwrap();
		assert!(!rec.person_signed);
	});
}

#[test]
fn attack_wrong_gateway_id_is_refused() {
	new_test_ext().execute_with(|| {
		register(D1);
		let (voter, sig) = signed_vote("gw-bad", D1, [7; 32], VoteKind::Direct);
		let mut ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		ticket.gateway_id = 0;
		let payload = Ledger::certified_vote_ticket_payload(&D1, &voter, &ticket);
		ticket.signature = UserProof::Classic(MultiSignature::Sr25519(ticket_issuer_pair().sign(&payload)));
		assert_noop!(
			Ledger::record_certified_vote(origin(), D1, voter, [7; 32], VoteKind::Direct, sig, ticket),
			Error::<Test>::BadGatewayId
		);
	});
}

#[test]
fn attack_requirements_lock_at_the_first_vote() {
	new_test_ext().execute_with(|| {
		register(D1);
		assert_ok!(Ledger::set_decision_requirements(origin(), D1, Some(2), true));
		assert_noop!(vote("need-3v", D1, [7; 32]), Error::<Test>::RequirementNotMet);
		let (voter, sig) = signed_vote("need-3v-ok", D1, [7; 32], VoteKind::Direct);
		let ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		assert_ok!(Ledger::record_certified_vote(
			origin(),
			D1,
			voter,
			[7; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 1);
		assert_noop!(
			Ledger::set_decision_requirements(origin(), D1, None, false),
			Error::<Test>::RequirementsLocked
		);
	});
}

#[test]
fn attack_person_sign_withdrawal_keeps_the_vote_out_of_later_three_v() {
	new_test_ext().execute_with(|| {
		PersonSignOn::set(false);
		register(D1);
		let (voter, sig) = signed_vote("nocert", D1, [7; 32], VoteKind::Direct);
		let ticket = signed_vote_ticket(D1, &voter, [9; 32], 3, false);
		assert_ok!(Ledger::record_certified_vote(
			origin(),
			D1,
			voter,
			[7; 32],
			VoteKind::Direct,
			sig,
			ticket
		));
		assert_eq!(VoteCount::<Test>::get(D1), 1);
		assert_eq!(ThreeVVoteCount::<Test>::get(D1), 0);
		PersonSignOn::set(true);
	});
}
