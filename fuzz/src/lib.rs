//! Shared helpers for independent coali-chain fuzz targets (local mock only).
#![allow(dead_code)]
#![allow(unused_imports)]

pub mod ledger_mock;
pub mod pq_mock;

pub use ledger_mock::{
	new_ledger_ext, FuzzIdentity, FuzzLedger, IdentityCall, LedgerCall, LedgerOrigin, LedgerTest,
};
pub use pq_mock::{
	account, new_pq_ext, pair, remark_call, validate_ext, ChainTag, PqKeys, PqTest, RuntimeCall,
	RuntimeOrigin as PqOrigin,
};
