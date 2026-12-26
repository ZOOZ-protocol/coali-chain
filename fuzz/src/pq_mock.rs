//! Minimal Test runtime for `pallet_pq_keys` fuzz targets.

use frame_support::{
	derive_impl, dispatch::GetDispatchInfo, parameter_types, traits::Contains,
};
use frame_system::EnsureRoot;
use pallet_pq_keys::{CheckPqSignature, MlDsa65Signature};
use sp_core::{sr25519, Pair};
use sp_runtime::{
	traits::{IdentityLookup, TransactionExtension, TxBaseImplication},
	transaction_validity::TransactionSource,
	AccountId32, BuildStorage,
};

type Block = frame_system::mocking::MockBlock<PqTest>;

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
	pub struct PqTest;

	#[runtime::pallet_index(0)]
	pub type System = frame_system::Pallet<PqTest>;

	#[runtime::pallet_index(1)]
	pub type PqKeys = pallet_pq_keys::Pallet<PqTest>;

	#[runtime::pallet_index(2)]
	pub type Utility = pallet_utility::Pallet<PqTest>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for PqTest {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
}

parameter_types! {
	pub const ChainTag: [u8; 8] = *b"coali-fz";
}

pub struct LedgerAttesters;
impl Contains<AccountId32> for LedgerAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == account(&pair("LedgerAttester"))
	}
}

pub struct IdentityAttesters;
impl Contains<AccountId32> for IdentityAttesters {
	fn contains(who: &AccountId32) -> bool {
		*who == account(&pair("IdentityAttester"))
	}
}

impl pallet_pq_keys::Config for PqTest {
	type CallProxyReal = ();
	type ChainTag = ChainTag;
	type AdminOrigin = EnsureRoot<AccountId32>;
	type IsLedgerAttester = LedgerAttesters;
	type IsIdentityAttester = IdentityAttesters;
	type WeightInfo = ();
}

impl pallet_utility::Config for PqTest {
	type RuntimeEvent = RuntimeEvent;
	type RuntimeCall = RuntimeCall;
	type PalletsOrigin = OriginCaller;
	type WeightInfo = ();
}

pub fn pair(seed: &str) -> sr25519::Pair {
	sr25519::Pair::from_string(&format!("//{seed}"), None).expect("valid seed")
}

pub fn account(p: &sr25519::Pair) -> AccountId32 {
	AccountId32::from(p.public().0)
}

pub fn new_pq_ext() -> sp_io::TestExternalities {
	let storage = frame_system::GenesisConfig::<PqTest>::default().build_storage().unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.execute_with(|| System::set_block_number(1));
	ext
}

pub fn remark_call(data: Vec<u8>) -> RuntimeCall {
	RuntimeCall::System(frame_system::Call::remark { remark: data })
}

/// Run `CheckPqSignature::validate` for `who` over `call`.
pub fn validate_ext(
	who: AccountId32,
	sig: Option<MlDsa65Signature>,
	call: &RuntimeCall,
) -> Result<(), sp_runtime::transaction_validity::TransactionValidityError> {
	use codec::Encode;
	let ext = match sig {
		Some(s) => CheckPqSignature::<PqTest>::from_signature(s),
		None => CheckPqSignature::<PqTest>::new(),
	};
	let info = call.get_dispatch_info();
	let implication = TxBaseImplication(call);
	let origin = RuntimeOrigin::signed(who);
	ext.validate(
		origin,
		call,
		&info,
		call.encoded_size(),
		(),
		&implication,
		TransactionSource::External,
	)
	.map(|_| ())
}
