//! Minimal Test runtime for decoding `pallet_coali_ledger::Call` (fuzz only).

use frame_support::{derive_impl, parameter_types};
use frame_system::EnsureRoot;
use sp_runtime::{traits::IdentityLookup, AccountId32, BuildStorage, MultiSignature, MultiSigner};

type Block = frame_system::mocking::MockBlock<LedgerTest>;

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
	pub struct LedgerTest;

	#[runtime::pallet_index(0)]
	pub type System = frame_system::Pallet<LedgerTest>;

	#[runtime::pallet_index(1)]
	pub type Ledger = pallet_coali_ledger::Pallet<LedgerTest>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for LedgerTest {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
}

frame_support::ord_parameter_types! {
	pub const IdentityAttester: AccountId32 = AccountId32::new([42; 32]);
}

parameter_types! {
	pub const ChainTag: [u8; 8] = *b"coali-fz";
	pub static Now: u64 = 1_800_000_000_000;
	pub static MaxTrustsPerBlock: u32 = 32;
	pub static TrustBlockQuota: sp_runtime::Perbill = sp_runtime::Perbill::from_percent(15);
	pub static TrustChangePeriod: u64 = 3_600_000;
}

pub struct MockTime;
impl frame_support::traits::UnixTime for MockTime {
	fn now() -> core::time::Duration {
		core::time::Duration::from_millis(Now::get())
	}
}

impl pallet_coali_ledger::Config for LedgerTest {
	type AdminOrigin = EnsureRoot<AccountId32>;
	type Signature = MultiSignature;
	type Signer = MultiSigner;
	type ChainTag = ChainTag;
	type Time = MockTime;
	type ElectorateOrigin = frame_system::EnsureSignedBy<IdentityAttester, AccountId32>;
	type MinVotingPeriod = frame_support::traits::ConstU64<3_600_000>;
	type VoteGrace = frame_support::traits::ConstU64<86_400_000>;
	type MaxRevealsPerCall = frame_support::traits::ConstU32<100>;
	type MaxTrustsPerBlock = MaxTrustsPerBlock;
	type TrustBlockQuota = TrustBlockQuota;
	type TrustChangePeriod = TrustChangePeriod;
	type OnTrustChanged = ();
	type OnAttesterRemoved = ();
	type IsCertifiedTicketIssuer = frame_system::EnsureSignedBy<IdentityAttester, AccountId32>;
	type WeightInfo = ();
}

pub type LedgerCall = pallet_coali_ledger::Call<LedgerTest>;

pub fn new_ledger_ext() -> sp_io::TestExternalities {
	let storage = frame_system::GenesisConfig::<LedgerTest>::default().build_storage().unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.execute_with(|| System::set_block_number(1));
	ext
}
