//! Minimal Test runtime for decoding & dispatching `pallet_coali_ledger::Call` and `pallet_identity::Call` (fuzz only).

use frame_support::{
	derive_impl, parameter_types,
	traits::{ConstU128, Contains},
};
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
	pub type Balances = pallet_balances::Pallet<LedgerTest>;

	#[runtime::pallet_index(2)]
	pub type Ledger = pallet_coali_ledger::Pallet<LedgerTest>;

	#[runtime::pallet_index(3)]
	pub type Identity = pallet_identity::Pallet<LedgerTest>;
}

#[derive_impl(frame_system::config_preludes::TestDefaultConfig)]
impl frame_system::Config for LedgerTest {
	type Block = Block;
	type AccountId = AccountId32;
	type Lookup = IdentityLookup<AccountId32>;
	type AccountData = pallet_balances::AccountData<u128>;
}

#[derive_impl(pallet_balances::config_preludes::TestDefaultConfig)]
impl pallet_balances::Config for LedgerTest {
	type Balance = u128;
	type AccountStore = System;
	type ExistentialDeposit = ConstU128<1_000_000>;
	type RuntimeHoldReason = RuntimeHoldReason;
}

frame_support::ord_parameter_types! {
	pub const IdentityAttester: AccountId32 = AccountId32::new([42; 32]);
}

pub fn identity_attester() -> AccountId32 {
	AccountId32::new([42; 32])
}

parameter_types! {
	pub const ChainTag: [u8; 8] = *b"coali-fz";
	pub static Now: u64 = 1_800_000_000_000;
	pub static MaxTrustsPerBlock: u32 = 32;
	pub static TrustBlockQuota: sp_runtime::Perbill = sp_runtime::Perbill::from_percent(15);
	pub static TrustChangePeriod: u64 = 3_600_000;
	pub const MaxCompanyLen: u32 = 64;
	pub const MaxAttestationsPerAddress: u32 = 16;
	pub const MaxUncertifiedAttestationsPerAddress: u32 = 8;
	pub const MaxKycDuration: u64 = 10 * 365 * 24 * 60 * 60 * 1_000;
	pub const AppDeposit: u128 = 100 * 1_000_000_000;
	pub const MaxGatewayNameLen: u32 = 64;
	pub const MaxAppVersionLen: u32 = 32;
}

pub struct MockTime;
impl frame_support::traits::UnixTime for MockTime {
	fn now() -> core::time::Duration {
		core::time::Duration::from_millis(Now::get())
	}
}

pub struct FuzzCertifiedIssuers;
impl Contains<AccountId32> for FuzzCertifiedIssuers {
	fn contains(who: &AccountId32) -> bool {
		if *who == identity_attester() {
			return true;
		}
		let Some(app_id) = pallet_identity::AppOfAttester::<LedgerTest>::get(who) else {
			return false;
		};
		pallet_identity::Apps::<LedgerTest>::get(app_id).is_some_and(|app| {
			app.status == pallet_identity::AppStatus::Approved && app.identity_attester_approved
		})
	}
}

impl pallet_identity::Config for LedgerTest {
	type AdminOrigin = EnsureRoot<AccountId32>;
	type IsIdentityAttester = IdentityAttester;
	type Time = MockTime;
	type Signature = MultiSignature;
	type Signer = MultiSigner;
	type ChainTag = ChainTag;
	type MaxCompanyLen = MaxCompanyLen;
	type MaxAttestationsPerAddress = MaxAttestationsPerAddress;
	type MaxUncertifiedAttestationsPerAddress = MaxUncertifiedAttestationsPerAddress;
	type MaxKycDuration = MaxKycDuration;
	type Currency = Balances;
	type RuntimeHoldReason = RuntimeHoldReason;
	type AppDeposit = AppDeposit;
	type MaxGatewayNameLen = MaxGatewayNameLen;
	type MaxAppVersionLen = MaxAppVersionLen;
	type BenchmarkHelper = ();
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
	type IsCertifiedTicketIssuer = FuzzCertifiedIssuers;
	type CertifiedTicketPq = ();
	type MaxTicketTtl = frame_support::traits::ConstU64<86_400_000>;
	type ThreeV = FuzzThreeV;
	type BenchmarkHelper = ();
	type WeightInfo = ();
}

pub struct FuzzThreeV;
impl pallet_coali_ledger::ThreeVLookup<AccountId32> for FuzzThreeV {
	fn approved_gateway(id: u32) -> Option<(AccountId32, u8)> {
		pallet_identity::KycGateways::<LedgerTest>::get(id).and_then(|g| {
			if g.approved {
				Some((g.key, g.anti_duplicate))
			} else {
				None
			}
		})
	}
	fn gateway_id_of(key: &AccountId32) -> Option<u32> {
		pallet_identity::Pallet::<LedgerTest>::approved_gateway_of(key)
	}
	fn person_sign_version(app: &AccountId32) -> Option<std::vec::Vec<u8>> {
		pallet_identity::Pallet::<LedgerTest>::person_sign_cert(app).map(|c| c.version.into_inner())
	}
}

pub type LedgerCall = pallet_coali_ledger::Call<LedgerTest>;
pub type IdentityCall = pallet_identity::Call<LedgerTest>;
pub use self::{Identity as FuzzIdentity, Ledger as FuzzLedger, RuntimeOrigin as LedgerOrigin};

pub fn new_ledger_ext() -> sp_io::TestExternalities {
	let mut storage = frame_system::GenesisConfig::<LedgerTest>::default().build_storage().unwrap();
	pallet_balances::GenesisConfig::<LedgerTest> {
		balances: vec![
			(AccountId32::new([42; 32]), 1_000_000_000_000),
			(AccountId32::new([7; 32]), 1_000_000_000_000),
			(AccountId32::new([8; 32]), 1_000_000_000_000),
			(AccountId32::new([9; 32]), 1_000_000_000_000),
		],
		..Default::default()
	}
	.assimilate_storage(&mut storage)
	.unwrap();
	let mut ext: sp_io::TestExternalities = storage.into();
	ext.execute_with(|| System::set_block_number(1));
	ext
}
