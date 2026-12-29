//! Three fee levels for votes and trusts.
//!
//! Level 1 is the usual weight and length fee: ordinary transactions, uncertified votes and
//! trusts, and a certified trust revoke. Level 2 is a flat dollar price for a certified ticket
//! without anti-duplicate. Level 3 is a flat dollar price for a certified ticket from an
//! approved gateway whose anti-duplicate kind is 1 or 2.
//!
//! A mixed batch charges each call at its own level. If a level 2 or 3 call fails, only the
//! real weight and length fee of that certified call is kept.
//!
//! Quote, prepaid withdraw and final settlement all walk the same call tree. Level 2 and 3
//! votes and trusts are refused inside `utility.if_else`, `utility.batch`, `utility.force_batch`,
//! `multisig.as_multi` / `approve_as_multi` when the threshold is greater than 1, and under
//! wrappers that return Ok when the inner call fails: `proxy`, `proxy_announced`, `sudo`,
//! `sudo_as`, `sudo_unchecked_weight` and `utility.dispatch_as`.

use alloc::vec::Vec;
use codec::Encode;
use frame_support::dispatch::{DispatchInfo, GetDispatchInfo, Pays};

use crate::{pq_fee, Runtime, RuntimeCall};

/// One priced leaf, in dispatch order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafLevel {
	One,
	Two,
	Three,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeeParts {
	pub level1: u128,
	pub level2: u128,
	pub level3: u128,
}

impl FeeParts {
	pub fn total(self) -> u128 {
		self.level1.saturating_add(self.level2).saturating_add(self.level3)
	}

	fn add(&mut self, other: Self) {
		self.level1 = self.level1.saturating_add(other.level1);
		self.level2 = self.level2.saturating_add(other.level2);
		self.level3 = self.level3.saturating_add(other.level3);
	}

	fn level1_only(amount: u128) -> Self {
		Self { level1: amount, level2: 0, level3: 0 }
	}
}

fn gateway_level(gateway_id: u32) -> LeafLevel {
	if gateway_id == 0 {
		return LeafLevel::Two;
	}
	match <crate::configs::RuntimeThreeV as pallet_coali_ledger::ThreeVLookup<_>>::approved_gateway(gateway_id) {
		Some((_, 1 | 2)) => LeafLevel::Three,
		_ => LeafLevel::Two,
	}
}

fn leaf_level(call: &RuntimeCall) -> Option<LeafLevel> {
	match call {
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote { .. }) |
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust { .. }) |
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_vote_by_app { .. }) |
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_trust_by_app { .. }) => {
			Some(LeafLevel::One)
		},
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote { ticket, .. }) |
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_vote_by_app {
			ticket, ..
		}) => Some(gateway_level(ticket.gateway_id)),
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_trust {
			action,
			ticket,
			..
		}) |
		RuntimeCall::CoaliLedger(pallet_coali_ledger::Call::record_certified_trust_by_app {
			action,
			ticket,
			..
		}) => {
			if *action == pallet_coali_ledger::TrustAction::Revoke {
				Some(LeafLevel::One)
			} else if let Some(ticket) = ticket {
				Some(gateway_level(ticket.gateway_id))
			} else {
				Some(LeafLevel::One)
			}
		},
		_ => None,
	}
}

fn is_protocol(level: LeafLevel) -> bool {
	matches!(level, LeafLevel::Two | LeafLevel::Three)
}

/// Shared walk: every priced leaf, in dispatch order. Quote, withdraw and settlement use this.
fn walk_leaves(call: &RuntimeCall, out: &mut Vec<(LeafLevel, RuntimeCall)>) {
	if let Some(level) = leaf_level(call) {
		out.push((level, call.clone()));
		return;
	}
	match call {
		RuntimeCall::Utility(pallet_utility::Call::batch { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::force_batch { calls }) => {
			for inner in calls {
				walk_leaves(inner, out);
			}
		},
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, .. }) => walk_leaves(call, out),
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			walk_leaves(main, out);
			walk_leaves(fallback, out);
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { call, .. }) |
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced { call, .. }) => walk_leaves(call, out),
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { call, .. }) |
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { call, .. }) => {
			walk_leaves(call, out)
		},
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { call }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { call, .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { call, .. }) => walk_leaves(call, out),
		_ => out.push((LeafLevel::One, call.clone())),
	}
}

pub fn leaves(call: &RuntimeCall) -> Vec<(LeafLevel, RuntimeCall)> {
	let mut out = Vec::new();
	walk_leaves(call, &mut out);
	out
}

pub fn contains_protocol(call: &RuntimeCall) -> bool {
	leaves(call).iter().any(|(level, _)| is_protocol(*level))
}

fn contains_level1(call: &RuntimeCall) -> bool {
	leaves(call).iter().any(|(level, _)| matches!(level, LeafLevel::One))
}

/// Level 2 and 3 votes and trusts need a price published within `MaxPriceAge`.
pub fn requires_fresh_price(call: &RuntimeCall) -> bool {
	contains_protocol(call)
}

/// `utility.if_else` may not wrap a level 2 or 3 vote or trust.
pub fn protocol_inside_if_else(call: &RuntimeCall) -> bool {
	match call {
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			contains_protocol(main) || contains_protocol(fallback)
		},
		RuntimeCall::Utility(pallet_utility::Call::batch { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::force_batch { calls }) => {
			calls.iter().any(protocol_inside_if_else)
		},
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, .. }) => {
			protocol_inside_if_else(call)
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { call, .. }) |
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced { call, .. }) => {
			protocol_inside_if_else(call)
		},
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { call, .. }) |
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { call, .. }) => {
			protocol_inside_if_else(call)
		},
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { call }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { call, .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { call, .. }) => protocol_inside_if_else(call),
		_ => false,
	}
}

/// Level 2 and 3 votes and trusts may not sit in a partial batch, an open multisig, or a
/// wrapper that returns Ok when the inner call fails.
/// Still allowed: `batch_all`, `as_multi_threshold_1`, `as_derivative`, `dispatch_as_fallible`
/// and `with_weight`, including when they wrap `batch_all`.
pub fn protocol_in_partial_batch_or_open_multisig(call: &RuntimeCall) -> bool {
	match call {
		RuntimeCall::Utility(pallet_utility::Call::batch { .. }) |
		RuntimeCall::Utility(pallet_utility::Call::force_batch { .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { .. }) => contains_protocol(call),
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { .. }) |
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced { .. }) => contains_protocol(call),
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { .. }) => contains_protocol(call),
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { threshold, call, .. })
			if *threshold > 1 =>
		{
			contains_protocol(call)
		},
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) => {
			calls.iter().any(protocol_in_partial_batch_or_open_multisig)
		},
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, .. }) => {
			protocol_in_partial_batch_or_open_multisig(call)
		},
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			protocol_in_partial_batch_or_open_multisig(main) ||
				protocol_in_partial_batch_or_open_multisig(fallback)
		},
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { call, .. }) |
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { call, .. }) => {
			protocol_in_partial_batch_or_open_multisig(call)
		},
		_ => false,
	}
}

fn flat(level: LeafLevel) -> u128 {
	match level {
		LeafLevel::One => 0,
		LeafLevel::Two => pallet_zooz_economy::Pallet::<Runtime>::level2_fee(),
		LeafLevel::Three => pallet_zooz_economy::Pallet::<Runtime>::level3_fee(),
	}
}

fn discounted(len: u32, info: &DispatchInfo, tip: u128, pq_bytes: u32) -> u128 {
	let full = pallet_transaction_payment::Pallet::<Runtime>::compute_fee(len, info, tip);
	pq_fee::fee_after_pq_discount(full, len, pq_bytes, info.pays_fee)
}

fn actual_discounted(
	len: u32,
	info: &DispatchInfo,
	post_info: &frame_support::dispatch::PostDispatchInfo,
	tip: u128,
	pq_bytes: u32,
) -> u128 {
	let full = pallet_transaction_payment::Pallet::<Runtime>::compute_actual_fee(len, info, post_info, tip);
	pq_fee::fee_after_pq_discount(full, len, pq_bytes, post_info.pays_fee(info))
}

/// Weight and length fee of one certified call, with the ML-DSA discount.
pub fn call_normal_fee(call: &RuntimeCall) -> u128 {
	let info = call.get_dispatch_info();
	let len = call.encoded_size() as u32;
	let pq = pq_fee::call_pq_bytes(call);
	let weight = pallet_zooz_economy::Pallet::<Runtime>::weight_fee(info.total_weight().ref_time());
	let length = pallet_zooz_economy::Pallet::<Runtime>::length_fee_split(len, pq);
	weight.saturating_add(length)
}

fn success_parts_for_leaf(level: LeafLevel, normal: u128) -> FeeParts {
	match level {
		LeafLevel::One => FeeParts::level1_only(normal),
		LeafLevel::Two => FeeParts { level1: 0, level2: flat(LeafLevel::Two), level3: 0 },
		LeafLevel::Three => FeeParts { level1: 0, level2: 0, level3: flat(LeafLevel::Three) },
	}
}

/// Success price of `call`, excluding the tip. Protocol-only sends pay the flats only.
pub fn success_parts(call: &RuntimeCall, len: u32, info: &DispatchInfo, pq_bytes: u32) -> FeeParts {
	if info.pays_fee == Pays::No {
		return FeeParts::default();
	}
	let leaves = leaves(call);
	let protocol = leaves.iter().filter(|(level, _)| is_protocol(*level)).count();
	if protocol == 0 {
		return FeeParts::level1_only(discounted(len, info, 0, pq_bytes));
	}
	let mut parts = FeeParts::default();
	for (level, _) in &leaves {
		if is_protocol(*level) {
			parts.add(success_parts_for_leaf(*level, 0));
		}
	}
	if contains_level1(call) {
		parts.level1 = parts.level1.saturating_add(remainder_level1_fee(call, len, info, pq_bytes));
	}
	parts
}

fn remainder_level1_fee(call: &RuntimeCall, len: u32, info: &DispatchInfo, pq_bytes: u32) -> u128 {
	let rewritten = strip_protocol(call).unwrap_or_else(|| {
		RuntimeCall::System(frame_system::Call::remark { remark: Vec::new() })
	});
	let body = len.saturating_sub(call.encoded_size() as u32);
	let new_len = body.saturating_add(rewritten.encoded_size() as u32);
	let mut priced = rewritten.get_dispatch_info();
	priced.extension_weight = info.extension_weight;
	let pq = pq_fee::call_pq_bytes(&rewritten)
		.saturating_add(pq_bytes.saturating_sub(pq_fee::call_pq_bytes(call)));
	discounted(new_len, &priced, 0, pq)
}

fn strip_protocol(call: &RuntimeCall) -> Option<RuntimeCall> {
	if matches!(leaf_level(call), Some(LeafLevel::Two | LeafLevel::Three)) {
		return None;
	}
	match call {
		RuntimeCall::Utility(pallet_utility::Call::batch { calls }) => {
			strip_list(calls).map(|calls| RuntimeCall::Utility(pallet_utility::Call::batch { calls }))
		},
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) => strip_list(calls)
			.map(|calls| RuntimeCall::Utility(pallet_utility::Call::batch_all { calls })),
		RuntimeCall::Utility(pallet_utility::Call::force_batch { calls }) => strip_list(calls)
			.map(|calls| RuntimeCall::Utility(pallet_utility::Call::force_batch { calls })),
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { index, call }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Utility(pallet_utility::Call::as_derivative {
					index: *index,
					call: alloc::boxed::Box::new(call),
				})
			})
		},
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { as_origin, call }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Utility(pallet_utility::Call::dispatch_as {
					as_origin: as_origin.clone(),
					call: alloc::boxed::Box::new(call),
				})
			})
		},
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { as_origin, call }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible {
					as_origin: as_origin.clone(),
					call: alloc::boxed::Box::new(call),
				})
			})
		},
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, weight }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Utility(pallet_utility::Call::with_weight {
					call: alloc::boxed::Box::new(call),
					weight: *weight,
				})
			})
		},
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			let main_s = strip_protocol(main);
			let fallback_s = strip_protocol(fallback);
			if main_s.is_none() && fallback_s.is_none() {
				None
			} else {
				Some(RuntimeCall::Utility(pallet_utility::Call::if_else {
					main: alloc::boxed::Box::new(main_s.unwrap_or_else(|| (**main).clone())),
					fallback: alloc::boxed::Box::new(fallback_s.unwrap_or_else(|| (**fallback).clone())),
				}))
			}
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { real, force_proxy_type, call }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Proxy(pallet_proxy::Call::proxy {
					real: real.clone(),
					force_proxy_type: force_proxy_type.clone(),
					call: alloc::boxed::Box::new(call),
				})
			})
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced {
			delegate,
			real,
			force_proxy_type,
			call,
		}) => strip_protocol(call).map(|call| {
			RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced {
				delegate: delegate.clone(),
				real: real.clone(),
				force_proxy_type: force_proxy_type.clone(),
				call: alloc::boxed::Box::new(call),
			})
		}),
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { other_signatories, call }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 {
					other_signatories: other_signatories.clone(),
					call: alloc::boxed::Box::new(call),
				})
			})
		},
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi {
			threshold,
			other_signatories,
			maybe_timepoint,
			call,
			max_weight,
		}) => strip_protocol(call).map(|call| {
			RuntimeCall::Multisig(pallet_multisig::Call::as_multi {
				threshold: *threshold,
				other_signatories: other_signatories.clone(),
				maybe_timepoint: *maybe_timepoint,
				call: alloc::boxed::Box::new(call),
				max_weight: *max_weight,
			})
		}),
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { call }) => strip_protocol(call)
			.map(|call| RuntimeCall::Sudo(pallet_sudo::Call::sudo { call: alloc::boxed::Box::new(call) })),
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { call, weight }) => {
			strip_protocol(call).map(|call| {
				RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight {
					call: alloc::boxed::Box::new(call),
					weight: *weight,
				})
			})
		},
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { who, call }) => strip_protocol(call).map(|call| {
			RuntimeCall::Sudo(pallet_sudo::Call::sudo_as {
				who: who.clone(),
				call: alloc::boxed::Box::new(call),
			})
		}),
		_ => Some(call.clone()),
	}
}

fn strip_list(calls: &[RuntimeCall]) -> Option<Vec<RuntimeCall>> {
	let kept: Vec<_> = calls.iter().filter_map(strip_protocol).collect();
	if kept.is_empty() {
		None
	} else {
		Some(kept)
	}
}

fn utility_item_outcomes() -> Vec<bool> {
	let Some(index) = frame_system::Pallet::<Runtime>::extrinsic_index() else {
		return Vec::new();
	};
	let mut out = Vec::new();
	for record in frame_system::Pallet::<Runtime>::read_events_no_consensus() {
		let same = matches!(record.phase, frame_system::Phase::ApplyExtrinsic(i) if i == index);
		if !same {
			continue;
		}
		match record.event {
			crate::RuntimeEvent::Utility(pallet_utility::Event::ItemCompleted) => out.push(true),
			crate::RuntimeEvent::Utility(pallet_utility::Event::ItemFailed { .. }) => out.push(false),
			_ => {},
		}
	}
	out
}

/// Settle one node of the same tree `walk_leaves` uses.
fn settle_call(call: &RuntimeCall, failed: bool, events: &mut core::slice::Iter<bool>) -> FeeParts {
	if failed {
		return if contains_protocol(call) {
			let mut parts = FeeParts::default();
			for (level, leaf) in leaves(call) {
				if is_protocol(level) {
					parts.level1 = parts.level1.saturating_add(call_normal_fee(&leaf));
				}
			}
			parts
		} else {
			FeeParts::level1_only(call_normal_fee(call))
		};
	}
	if let Some(level) = leaf_level(call) {
		return if is_protocol(level) {
			success_parts_for_leaf(level, call_normal_fee(call))
		} else {
			// Level 1 leaves are priced once by `remainder_level1_fee`.
			FeeParts::default()
		};
	}
	match call {
		RuntimeCall::Utility(pallet_utility::Call::batch { calls }) |
		RuntimeCall::Utility(pallet_utility::Call::force_batch { calls }) => {
			let mut parts = FeeParts::default();
			for inner in calls {
				let ok = events.next().copied().unwrap_or(true);
				parts.add(settle_call(inner, !ok, events));
			}
			parts
		},
		RuntimeCall::Utility(pallet_utility::Call::batch_all { calls }) => {
			let mut parts = FeeParts::default();
			for inner in calls {
				let _ = events.next();
				parts.add(settle_call(inner, false, events));
			}
			parts
		},
		RuntimeCall::Utility(pallet_utility::Call::as_derivative { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::dispatch_as_fallible { call, .. }) |
		RuntimeCall::Utility(pallet_utility::Call::with_weight { call, .. }) => {
			settle_call(call, false, events)
		},
		RuntimeCall::Utility(pallet_utility::Call::if_else { main, fallback }) => {
			// Protocol inside if_else is refused at validation. Level 1 stays a normal fee.
			let _ = (main, fallback);
			FeeParts::level1_only(call_normal_fee(call))
		},
		RuntimeCall::Proxy(pallet_proxy::Call::proxy { call, .. }) |
		RuntimeCall::Proxy(pallet_proxy::Call::proxy_announced { call, .. }) => {
			settle_call(call, false, events)
		},
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi { call, .. }) |
		RuntimeCall::Multisig(pallet_multisig::Call::as_multi_threshold_1 { call, .. }) => {
			settle_call(call, false, events)
		},
		RuntimeCall::Sudo(pallet_sudo::Call::sudo { call }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_unchecked_weight { call, .. }) |
		RuntimeCall::Sudo(pallet_sudo::Call::sudo_as { call, .. }) => settle_call(call, false, events),
		_ => FeeParts::default(),
	}
}

/// Amount actually charged after dispatch, and the split across levels.
pub fn settled_parts(
	call: &RuntimeCall,
	len: u32,
	info: &DispatchInfo,
	post_info: &frame_support::dispatch::PostDispatchInfo,
	pq_bytes: u32,
	tip: u128,
	success: bool,
) -> FeeParts {
	if info.pays_fee == Pays::No {
		return FeeParts::level1_only(tip);
	}
	if !contains_protocol(call) {
		let fee = actual_discounted(len, info, post_info, tip, pq_bytes);
		return FeeParts::level1_only(fee);
	}
	if !success {
		let fee = actual_discounted(len, info, post_info, tip, pq_bytes);
		return FeeParts::level1_only(fee);
	}
	let events = utility_item_outcomes();
	let mut iter = events.iter();
	let mut parts = settle_call(call, false, &mut iter);
	if contains_level1(call) {
		parts.level1 = parts.level1.saturating_add(remainder_level1_fee(call, len, info, pq_bytes));
	}
	parts.level1 = parts.level1.saturating_add(tip);
	parts
}

pub fn success_fee(call: &RuntimeCall, len: u32, info: &DispatchInfo, pq_bytes: u32) -> u128 {
	success_parts(call, len, info, pq_bytes).total()
}
