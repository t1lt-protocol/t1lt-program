use anchor_lang::prelude::*;

use crate::state::{Balances, Terms};

// Every instruction that changes a sale emits one of these through a self call,
// so nothing can cut it out of the logs. `seq` has no gaps within a sale.

#[event]
pub struct SaleCreated {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub creator: Pubkey,
    pub token_mint: Pubkey,
    pub collateral_mint: Pubkey,
    pub number: u64,
    pub token_decimals: u8,
    pub collateral_decimals: u8,
    pub metadata_hash: [u8; 32],
    pub platform_fee_bps: u16,
    pub settle_delay: u32,
    pub terms: Terms,
}

#[event]
pub struct TermsChanged {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub terms: Terms,
}

#[event]
pub struct MetadataChanged {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub metadata_hash: [u8; 32],
}

#[event]
pub struct SaleCancelled {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
}

#[event]
pub struct Traded {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub wallet: Pubkey,
    pub is_buy: bool,
    pub amount_in: u64,
    pub fee: u64,
    pub amount_out: u64,
    pub minimum_out: u64,
    pub balances: Balances,
}

#[event]
pub struct PauseChanged {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub by: Pubkey,
    pub paused: bool,
    pub reason: String,
}

#[event]
pub struct Settled {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub by: Pubkey,
    pub liquidity_collateral: u64,
    pub liquidity_tokens: u64,
    pub balances: Balances,
}

#[event]
pub struct Claimed {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub wallet: Pubkey,
    pub amount: u64,
    pub claimed_total: u64,
    pub balances: Balances,
}

#[event]
pub struct PaidOut {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub collateral: u64,
    pub tokens: u64,
    pub burned: u64,
    pub locked: u64,
}

#[event]
pub struct FeesCollected {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub platform: u64,
    pub creator: u64,
}

#[event]
pub struct DexPoolCreated {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub pool: Pubkey,
    pub position: Pubkey,
    pub collateral: u64,
    pub tokens: u64,
}

#[event]
pub struct LiquidityLocked {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
    pub position: Pubkey,
    pub unlocks_at: i64,
}

#[event]
pub struct SaleClosed {
    pub sale: Pubkey,
    pub seq: u64,
    pub at: i64,
}
