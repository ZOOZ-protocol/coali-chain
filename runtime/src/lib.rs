#![cfg_attr(not(feature = "std"), no_std)]

#[cfg(feature = "std")]
include!(concat!(env!("OUT_DIR"), "/wasm_binary.rs"));

pub mod apis;
#[cfg(feature = "runtime-benchmarks")]
mod benchmarks;
mod charge;
pub mod configs;
pub mod pq_fee;
pub mod protocol_fee;
#[cfg(feature = "pq-poc")]
pub mod pq_poc;

extern crate alloc;
use alloc::vec::Vec;
use sp_runtime::{
	generic, impl_opaque_keys,
	traits::{BlakeTwo256, IdentifyAccount, Verify},
	MultiAddress, MultiSignature,
};
#[cfg(feature = "std")]
use sp_version::NativeVersion;
use sp_version::RuntimeVersion;

pub use charge::ChargeTransactionPayment;
pub use frame_system::Call as SystemCall;
pub use pq_fee::{call_pq_bytes, extrinsic_pq_bytes, fee_after_pq_discount};
pub use pallet_balances::Call as BalancesCall;
pub use pallet_timestamp::Call as TimestampCall;
#[cfg(any(feature = "std", test))]
pub use sp_runtime::BuildStorage;

pub mod genesis_config_presets;

/// Opaque types. These are used by the CLI to instantiate machinery that don't need to know
/// the specifics of the runtime. They can then be made to be agnostic over specific formats
/// of data like extrinsics, allowing for them to continue syncing the network through upgrades
/// to even the core data structures.
pub mod opaque {
	use super::*;
	use sp_runtime::{
		generic,
		traits::{BlakeTwo256, Hash as HashT},
	};

	pub use sp_runtime::OpaqueExtrinsic as UncheckedExtrinsic;

	/// Opaque block header type.
	pub type Header = generic::Header<BlockNumber, BlakeTwo256>;
	/// Opaque block type.
	pub type Block = generic::Block<Header, UncheckedExtrinsic>;
	/// Opaque block identifier type.
	pub type BlockId = generic::BlockId<Block>;
	/// Opaque block hash type.
	pub type Hash = <BlakeTwo256 as HashT>::Output;
}

impl_opaque_keys! {
	pub struct SessionKeys {
		pub aura: Aura,
		pub grandpa: Grandpa,
	}
}

// To learn more about runtime versioning, see:
// https://docs.substrate.io/main-docs/build/upgrade#runtime-versioning
#[sp_version::runtime_version]
pub const VERSION: RuntimeVersion = RuntimeVersion {
	spec_name: alloc::borrow::Cow::Borrowed("coali"),
	impl_name: alloc::borrow::Cow::Borrowed("coali"),
	authoring_version: 1,
	// The version of the runtime specification. A full node will not attempt to use its native
	//   runtime in substitute for the on-chain Wasm runtime unless all of `spec_name`,
	//   `spec_version`, and `authoring_version` are the same between Wasm and native.
	// This value is set to 100 to notify Polkadot-JS App (https://polkadot.js.org/apps) to use
	//   the compatible custom types.
	// 212 (global length cap) was tagged runtime-211-rc3 and never setCoded.
	// 213 bills ML-DSA bytes at a reduced rate and every other byte at the full per-byte rate.
	// 214 adds identity v2 (KYC on a sub-address, person anti-duplicate, app registry).
	// 215 adds a country on positions. Existing categories migrate with country unset.
	// 216 puts IL on the original 12 positions and builds the category lookup registry.
	// The public catalog is added afterwards in sudo batches, not in the upgrade block.
	// 217: KYC without person code or person country, certified tickets, two exclusive
	// counts, end date changeable until the first vote, KYC erasure by the holder.
	// 218: three fee levels, burns, and a 24 h oracle age for KYC votes and trusts.
	// Local only. No setCode.
	spec_version: 218,
	impl_version: 1,
	apis: apis::RUNTIME_API_VERSIONS,
	// 4: TxExtension adds CheckPqSignature (durable ML-DSA-65 account keys).
	transaction_version: 4,
	system_version: 1,
};

mod block_times {
	/// This determines the average expected block time that we are targeting. Blocks will be
	/// produced at a minimum duration defined by `SLOT_DURATION`. `SLOT_DURATION` is picked up by
	/// `pallet_timestamp` which is in turn picked up by `pallet_aura` to implement `fn
	/// slot_duration()`.
	///
	/// Change this to adjust the block time.
	pub const MILLI_SECS_PER_BLOCK: u64 = 6000;

	// NOTE: Currently it is not possible to change the slot duration after the chain has started.
	// Attempting to do so will brick block production.
	pub const SLOT_DURATION: u64 = MILLI_SECS_PER_BLOCK;
}
pub use block_times::*;

// Time is measured by number of blocks.
pub const MINUTES: BlockNumber = 60_000 / (MILLI_SECS_PER_BLOCK as BlockNumber);
pub const HOURS: BlockNumber = MINUTES * 60;
pub const DAYS: BlockNumber = HOURS * 24;

pub const BLOCK_HASH_COUNT: BlockNumber = 2400;

// Unit = the base number of indivisible units for balances
pub const UNIT: Balance = 1_000_000_000;
pub const MILLI_UNIT: Balance = 1_000_000;
pub const MICRO_UNIT: Balance = 1_000;

/// Existential deposit.
pub const EXISTENTIAL_DEPOSIT: Balance = MILLI_UNIT;

/// The version information used to identify this runtime when compiled natively.
#[cfg(feature = "std")]
pub fn native_version() -> NativeVersion {
	NativeVersion { runtime_version: VERSION, can_author_with: Default::default() }
}

/// Alias to 512-bit hash when used in the context of a transaction signature on the chain.
pub type Signature = MultiSignature;

/// Some way of identifying an account on the chain. We intentionally make it equivalent
/// to the public key of our transaction signing scheme.
pub type AccountId = <<Signature as Verify>::Signer as IdentifyAccount>::AccountId;

/// Balance of an account.
pub type Balance = u128;

/// Index of a transaction in the chain.
pub type Nonce = u32;

/// A hash of some data used by the chain.
pub type Hash = sp_core::H256;

/// An index to a block.
pub type BlockNumber = u32;

/// The address format for describing accounts.
pub type Address = MultiAddress<AccountId, ()>;

/// Block header type as expected by this runtime.
pub type Header = generic::Header<BlockNumber, BlakeTwo256>;

/// Block type as expected by this runtime.
pub type Block = generic::Block<Header, UncheckedExtrinsic>;

/// A Block signed with a Justification
pub type SignedBlock = generic::SignedBlock<Block>;

/// BlockId type as expected by this runtime.
pub type BlockId = generic::BlockId<Block>;

/// The `TransactionExtension` to the basic transaction logic.
///
/// `CheckPqSignature` sits before `CheckGenesis` so genesis (and later era/nonce/…)
/// are part of the ML-DSA inherited implication, and **before** `CheckWeight` /
/// `ChargeTransactionPayment` so an invalid ML-DSA proof is rejected in the tx
/// pool with no fee. See `docs/pq/DEPLOY-ORDER.md`.
pub type TxExtension = (
	frame_system::AuthorizeCall<Runtime>,
	frame_system::CheckNonZeroSender<Runtime>,
	frame_system::CheckSpecVersion<Runtime>,
	frame_system::CheckTxVersion<Runtime>,
	pallet_pq_keys::CheckPqSignature<Runtime>,
	frame_system::CheckGenesis<Runtime>,
	frame_system::CheckEra<Runtime>,
	frame_system::CheckNonce<Runtime>,
	frame_system::CheckWeight<Runtime>,
	ChargeTransactionPayment,
	frame_metadata_hash_extension::CheckMetadataHash<Runtime>,
	frame_system::WeightReclaim<Runtime>,
);

#[cfg(test)]
mod tx_extension_order_tests {
	//! Compile-time documentation: CheckPq must stay ahead of weight/fees.
	#[test]
	fn check_pq_is_before_weight_and_payment() {
		let name = core::any::type_name::<crate::TxExtension>();
		let pq = name.find("CheckPqSignature").expect("CheckPqSignature in TxExtension");
		let weight = name.find("CheckWeight").expect("CheckWeight in TxExtension");
		let pay = name
			.find("ChargeTransactionPayment")
			.expect("ChargeTransactionPayment in TxExtension");
		assert!(pq < weight, "CheckPqSignature must precede CheckWeight");
		assert!(pq < pay, "CheckPqSignature must precede ChargeTransactionPayment");
	}
}

/// Unchecked extrinsic type as expected by this runtime.
pub type UncheckedExtrinsic =
	generic::UncheckedExtrinsic<Address, RuntimeCall, Signature, TxExtension>;

/// The payload being signed in transactions.
pub type SignedPayload = generic::SignedPayload<RuntimeCall, TxExtension>;

/// Executive: handles dispatch to the various modules.
pub type Executive = frame_executive::Executive<
	Runtime,
	Block,
	frame_system::ChainContext<Runtime>,
	Runtime,
	AllPalletsWithSystem,
>;

// Create the runtime by composing the FRAME pallets that were previously configured.
#[frame_support::runtime]
mod runtime {
	#[runtime::runtime]
	#[runtime::derive(
		RuntimeCall,
		RuntimeEvent,
		RuntimeError,
		RuntimeOrigin,
		RuntimeFreezeReason,
		RuntimeHoldReason,
		RuntimeSlashReason,
		RuntimeLockId,
		RuntimeTask,
		RuntimeViewFunction
	)]
	pub struct Runtime;

	#[runtime::pallet_index(0)]
	pub type System = frame_system;

	#[runtime::pallet_index(1)]
	pub type Timestamp = pallet_timestamp;

	// Proof of trust picks the validators; Session hands them to Aura and GRANDPA,
	// so these must be declared before Aura and Grandpa.
	#[runtime::pallet_index(8)]
	pub type Authorship = pallet_authorship;

	#[runtime::pallet_index(9)]
	pub type ProofOfTrust = pallet_proof_of_trust;

	#[runtime::pallet_index(10)]
	pub type Session = pallet_session;

	#[runtime::pallet_index(2)]
	pub type Aura = pallet_aura;

	#[runtime::pallet_index(3)]
	pub type Grandpa = pallet_grandpa;

	#[runtime::pallet_index(4)]
	pub type Balances = pallet_balances;

	#[runtime::pallet_index(5)]
	pub type TransactionPayment = pallet_transaction_payment;

	#[runtime::pallet_index(6)]
	pub type Sudo = pallet_sudo;

	// Coali proof ledger: decisions, vote commitments, trust events, tally snapshots.
	#[runtime::pallet_index(7)]
	pub type CoaliLedger = pallet_coali_ledger;

	// Durable ML-DSA-65 account keys + CheckPqSignature extension.
	#[runtime::pallet_index(20)]
	pub type PqKeys = pallet_pq_keys;

	#[runtime::pallet_index(11)]
	pub type ZoozEconomy = pallet_zooz_economy;

	// Tokens and NFTs anyone can create, paid in ZOOZ.
	#[runtime::pallet_index(12)]
	pub type Assets = pallet_assets;

	#[runtime::pallet_index(13)]
	pub type Nfts = pallet_nfts;

	#[runtime::pallet_index(14)]
	pub type TokenAllowlist = pallet_token_allowlist;

	// Several actions signed at once (e.g. create + name + mint a token).
	#[runtime::pallet_index(15)]
	pub type Utility = pallet_utility;

	// Several keys approving one call (sudo, then governance), and keys limited to some calls.
	#[runtime::pallet_index(16)]
	pub type Multisig = pallet_multisig;

	#[runtime::pallet_index(17)]
	pub type Proxy = pallet_proxy;

	// GRANDPA equivocation reports: past session keys and offences, handled by proof of trust.
	#[runtime::pallet_index(18)]
	pub type Historical = pallet_session::historical;

	#[runtime::pallet_index(19)]
	pub type Offences = pallet_offences;

	// Identity v2: KYC on a sub-address, person anti-duplicate, app registry.
	// Old yes/no `proofOfTrust.attest_identity` stays. Validators still use VerifiedTrust.
	#[runtime::pallet_index(21)]
	pub type Identity = pallet_identity;
}
