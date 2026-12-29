//! `ChargeTransactionPayment` that bills ML-DSA bytes at [`pallet_zooz_economy::PQ_LENGTH_DIVISOR`]
//! and every other byte at the full per-byte rate.
//!
//! SCALE encoding is a compact tip, the same as the stock extension, so transaction version 4
//! stays valid. The identifier stays `ChargeTransactionPayment` so the relayer's signed-extension
//! metadata still matches.
//!
//! `CheckPqSignature` is earlier in [`crate::TxExtension`] and records its signature size before
//! this extension's `validate` runs.
//!
//! Certified votes and trusts pay their KYC level. A stale oracle refuses those calls; level 1
//! keeps the last price. Level 2 and 3 are refused inside `if_else`, `batch`, `force_batch`,
//! open multisig (`as_multi` / `approve_as_multi` with threshold above 1), and wrappers that
//! swallow the inner error (`proxy`, `proxy_announced`, `sudo`, `sudo_as`,
//! `sudo_unchecked_weight`, `dispatch_as`).

use codec::{Decode, DecodeWithMemTracking, Encode};
use frame_support::{dispatch::DispatchResult, weights::Weight};
use pallet_transaction_payment::{OnChargeTransaction, WeightInfo};
use scale_info::TypeInfo;
use sp_runtime::{
	traits::{DispatchInfoOf, Dispatchable, Implication, PostDispatchInfoOf, TransactionExtension},
	transaction_validity::{
		InvalidTransaction, TransactionSource, TransactionValidityError, ValidTransaction,
	},
};

use crate::{pq_fee, protocol_fee, AccountId, Runtime, RuntimeCall};

#[derive(Encode, Decode, DecodeWithMemTracking, Clone, Eq, PartialEq, TypeInfo)]
pub struct ChargeTransactionPayment(#[codec(compact)] u128);

impl ChargeTransactionPayment {
	pub fn from(tip: u128) -> Self {
		Self(tip)
	}

	pub fn tip(&self) -> u128 {
		self.0
	}
}

impl core::fmt::Debug for ChargeTransactionPayment {
	fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
		write!(f, "ChargeTransactionPayment({:?})", self.0)
	}
}

pub enum Val {
	Charge { tip: u128, who: AccountId, fee_with_tip: u128, pq_bytes: u32 },
	NoCharge,
}

pub enum Pre {
	Charge {
		tip: u128,
		who: AccountId,
		liquidity_info: <<Runtime as pallet_transaction_payment::Config>::OnChargeTransaction as OnChargeTransaction<Runtime>>::LiquidityInfo,
		pq_bytes: u32,
		call: RuntimeCall,
	},
	NoCharge { refund: Weight },
}

fn pq_bytes_of(call: &RuntimeCall) -> u32 {
	pq_fee::call_pq_bytes(call).saturating_add(pallet_pq_keys::extension_pq_bytes())
}

fn success_fee_with_tip(call: &RuntimeCall, len: u32, info: &DispatchInfoOf<RuntimeCall>, tip: u128, pq_bytes: u32) -> u128 {
	protocol_fee::success_fee(call, len, info, pq_bytes).saturating_add(tip)
}

impl TransactionExtension<RuntimeCall> for ChargeTransactionPayment {
	const IDENTIFIER: &'static str = "ChargeTransactionPayment";
	type Implicit = ();
	type Val = Val;
	type Pre = Pre;

	fn weight(&self, _: &RuntimeCall) -> Weight {
		<Runtime as pallet_transaction_payment::Config>::WeightInfo::charge_transaction_payment()
	}

	fn validate(
		&self,
		origin: <RuntimeCall as Dispatchable>::RuntimeOrigin,
		call: &RuntimeCall,
		info: &DispatchInfoOf<RuntimeCall>,
		len: usize,
		_: (),
		_implication: &impl Implication,
		_source: TransactionSource,
	) -> Result<
		(ValidTransaction, Self::Val, <RuntimeCall as Dispatchable>::RuntimeOrigin),
		TransactionValidityError,
	> {
		let Ok(who) = frame_system::ensure_signed(origin.clone()) else {
			return Ok((ValidTransaction::default(), Val::NoCharge, origin));
		};
		if protocol_fee::protocol_inside_if_else(call) {
			return Err(InvalidTransaction::Custom(219).into());
		}
		if protocol_fee::protocol_in_partial_batch_or_open_multisig(call) {
			return Err(InvalidTransaction::Custom(220).into());
		}
		if protocol_fee::requires_fresh_price(call)
			&& !pallet_zooz_economy::Pallet::<Runtime>::price_fresh()
		{
			return Err(InvalidTransaction::Custom(218).into());
		}
		let tip = self.0;
		let pq_bytes = pq_bytes_of(call);
		let fee_with_tip = success_fee_with_tip(call, len as u32, info, tip, pq_bytes);
		<Runtime as pallet_transaction_payment::Config>::OnChargeTransaction::can_withdraw_fee(
			&who,
			call,
			info,
			fee_with_tip,
			tip,
		)?;
		let priority = pallet_transaction_payment::ChargeTransactionPayment::<Runtime>::get_priority(
			info,
			len,
			tip,
			fee_with_tip,
		);
		Ok((
			ValidTransaction { priority, ..Default::default() },
			Val::Charge { tip, who, fee_with_tip, pq_bytes },
			origin,
		))
	}

	fn prepare(
		self,
		val: Self::Val,
		_origin: &<RuntimeCall as Dispatchable>::RuntimeOrigin,
		call: &RuntimeCall,
		info: &DispatchInfoOf<RuntimeCall>,
		_len: usize,
	) -> Result<Self::Pre, TransactionValidityError> {
		match val {
			Val::Charge { tip, who, fee_with_tip, pq_bytes } => {
				let liquidity_info =
					<Runtime as pallet_transaction_payment::Config>::OnChargeTransaction::withdraw_fee(
						&who,
						call,
						info,
						fee_with_tip,
						tip,
					)?;
				Ok(Pre::Charge { tip, who, liquidity_info, pq_bytes, call: call.clone() })
			},
			Val::NoCharge => Ok(Pre::NoCharge { refund: self.weight(call) }),
		}
	}

	fn post_dispatch_details(
		pre: Self::Pre,
		info: &DispatchInfoOf<RuntimeCall>,
		post_info: &PostDispatchInfoOf<RuntimeCall>,
		len: usize,
		result: &DispatchResult,
	) -> Result<Weight, TransactionValidityError> {
		let (tip, who, liquidity_info, pq_bytes, call) = match pre {
			Pre::Charge { tip, who, liquidity_info, pq_bytes, call } => {
				(tip, who, liquidity_info, pq_bytes, call)
			},
			Pre::NoCharge { refund } => return Ok(refund),
		};
		let parts = protocol_fee::settled_parts(
			&call,
			len as u32,
			info,
			post_info,
			pq_bytes,
			tip,
			result.is_ok(),
		);
		let actual = parts.total();
		pallet_zooz_economy::Pallet::<Runtime>::set_fee_settlement(parts.level1, parts.level2, parts.level3);
		<Runtime as pallet_transaction_payment::Config>::OnChargeTransaction::correct_and_deposit_fee(
			&who,
			info,
			post_info,
			actual,
			tip,
			liquidity_info,
		)?;
		pallet_transaction_payment::Pallet::<Runtime>::deposit_fee_paid_event(who, actual, tip);
		Ok(Weight::zero())
	}
}
