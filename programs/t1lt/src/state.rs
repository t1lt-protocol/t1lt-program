use anchor_lang::prelude::*;

use crate::errors::SaleError;
use crate::math;

pub const CONFIG_SEED: &[u8] = b"config";
pub const SALE_SEED: &[u8] = b"sale";
pub const TOKEN_VAULT_SEED: &[u8] = b"token_vault";
pub const COLLATERAL_VAULT_SEED: &[u8] = b"collateral_vault";
pub const PARTICIPANT_SEED: &[u8] = b"participant";

pub const MIN_DURATION: i64 = 60;
pub const MAX_DURATION: i64 = 30 * 86_400;
/// How far ahead a sale can be announced.
pub const MAX_LEAD: i64 = 365 * 86_400;
pub const MAX_CLAIM_DELAY: u32 = 30 * 86_400;
pub const MAX_VESTING: u32 = 1_460 * 86_400;
pub const MAX_LP_LOCK: u32 = 3_650 * 86_400;
pub const MAX_FEE_BPS: u16 = 1_000;
/// Shorter than `RELEASE_DELAY`, so that others always get days to open the pool before a release.
pub const MAX_SETTLE_DELAY: u32 = 3 * 86_400;
/// After a pause everybody gets this long to notice before trading opens again.
pub const RESUME_NOTICE: i64 = 60;
/// And the creator cannot stop it again before this time has passed.
pub const PAUSE_GAP: i64 = 600;
/// A sale's nonce is its publishing time in milliseconds. It has to be fresh, and a sale cannot
/// be closed before it went stale, so the address of a closed sale never comes back. Old position
/// records can therefore not be used in a new sale.
pub const NONCE_LIFE: i64 = 150;
pub const NONCE_AHEAD: i64 = 60;
/// After this long without a DEX pool, admin and creator together may release its share. The DEX lets
/// a pool open at most 31 days ahead, so pools that a stranger parked there all trade before this.
pub const RELEASE_DELAY: i64 = 32 * 86_400;
/// 2^14 wallets.
pub const MAX_PROOF: usize = 14;

pub const VENUE_MANUAL: u8 = 0;
pub const VENUE_METEORA: u8 = 1;
pub const PRICE_CLOSING: u8 = 0;
pub const PRICE_CUSTOM: u8 = 1;
pub const UNSOLD_RETURN: u8 = 0;
pub const UNSOLD_BURN: u8 = 1;
pub const UNSOLD_LOCK: u8 = 2;

pub const DEX_NONE: u8 = 0;
pub const DEX_POOL_CREATED: u8 = 1;
pub const DEX_LOCKED: u8 = 2;

#[account]
#[derive(InitSpace)]
pub struct Config {
    pub bump: u8,
    pub admin: Pubkey,
    pub pending_admin: Pubkey,
    /// Owner of the token accounts that receive the platform's part of the swap fees.
    pub fee_authority: Pubkey,
    /// The stable coin sales may use. Wrapped SOL is always allowed.
    pub usdc_mint: Pubkey,
    /// Platform's part of the swap fees. The creator gets the rest.
    pub platform_fee_bps: u16,
    /// Seconds after the end from which anybody may settle a sale.
    pub settle_delay: u32,
    /// Stops buying and selling in every sale. Never stops claims or withdrawals.
    pub halted: bool,
    pub sale_count: u64,
    /// When the last halt ended. Zero if there was none.
    pub resumed_at: i64,
    pub reserved: [u8; 56],
}

impl Config {
    /// The same notice as after a pause of one sale, so the admin cannot be first either.
    pub fn trading_open(&self, now: i64) -> bool {
        !self.halted && now >= self.resumed_at + RESUME_NOTICE
    }
}

/// Everything the creator agrees to. Frozen when the sale starts.
#[derive(AnchorSerialize, AnchorDeserialize, InitSpace, Clone, Debug, PartialEq, Eq)]
pub struct Terms {
    pub start_weight_bps: u16,
    pub end_weight_bps: u16,
    pub start_at: i64,
    pub end_at: i64,
    pub swap_fee_bps: u16,
    pub sale_allocation: u64,
    pub seed_collateral: u64,
    /// Added to the price formula only. The vault never holds it.
    pub virtual_collateral: u64,
    pub sell_enabled: bool,
    pub min_contribution: u64,
    /// Zero means no limit.
    pub max_contribution: u64,
    /// Zero means no limit. Counts everything paid in, sales back are not subtracted.
    pub wallet_cap: u64,
    /// Zero bytes mean open to every wallet.
    pub allowlist_root: [u8; 32],
    pub claim_delay: u32,
    pub initial_unlock_bps: u16,
    pub cliff: u32,
    pub vesting: u32,
    pub venue: u8,
    pub liquidity_bps: u16,
    /// Tokens for the DEX pair, on top of the sale allocation.
    pub lp_token_reserve: u64,
    pub price_policy: u8,
    /// Collateral base units per token base unit, as a fraction. Used with PRICE_CUSTOM, which is
    /// only for a creator who opens the pool by hand.
    pub custom_price_num: u64,
    pub custom_price_den: u64,
    pub lp_lock: u32,
    pub unsold_policy: u8,
}

impl Terms {
    pub fn validate(&self, now: i64) -> Result<()> {
        let weight = 100..=9_900u16;
        let bps = 0..=10_000u16;
        let length = self.end_at.checked_sub(self.start_at).ok_or(SaleError::InvalidTerms)?;
        let limit_ok = |limit: u64| limit == 0 || limit >= self.min_contribution;
        let ok = weight.contains(&self.start_weight_bps)
            && weight.contains(&self.end_weight_bps)
            && self.start_at > now
            && self.start_at <= now.saturating_add(MAX_LEAD)
            && (MIN_DURATION..=MAX_DURATION).contains(&length)
            && self.swap_fee_bps <= MAX_FEE_BPS
            && self.sale_allocation > 0
            && (self.seed_collateral > 0 || self.virtual_collateral > 0)
            && self.min_contribution > 0
            && limit_ok(self.max_contribution)
            && limit_ok(self.wallet_cap)
            && self.claim_delay <= MAX_CLAIM_DELAY
            && bps.contains(&self.initial_unlock_bps)
            && self.vesting <= MAX_VESTING
            && self.cliff <= self.vesting
            && self.venue <= VENUE_METEORA
            && bps.contains(&self.liquidity_bps)
            && self.price_policy <= PRICE_CUSTOM
            && (self.price_policy == PRICE_CLOSING || (self.custom_price_num > 0 && self.custom_price_den > 0))
            && self.lp_lock <= MAX_LP_LOCK
            && self.unsold_policy <= UNSOLD_LOCK
            && self.pool_opens_safely()
            && self.sale_allocation.checked_add(self.lp_token_reserve).is_some();
        require!(ok, SaleError::InvalidTerms);
        Ok(())
    }

    /// One large purchase in the last second lifts the closing price. If the pool then opens at that
    /// price, the bought tokens can be sold into it at once. With a share of at most twice the end
    /// weight, the purchase always costs more than the pool pays back. A fixed price above the closing
    /// price would pay back more at any share, so a pool that the program opens never has one.
    fn pool_opens_safely(&self) -> bool {
        self.venue == VENUE_MANUAL
            || (self.price_policy == PRICE_CLOSING && u32::from(self.liquidity_bps) <= 2 * u32::from(self.end_weight_bps))
    }

    pub fn deposit_tokens(&self) -> u64 {
        self.sale_allocation + self.lp_token_reserve
    }
}

#[account]
#[derive(InitSpace)]
pub struct Sale {
    pub bump: u8,
    pub creator: Pubkey,
    pub token_mint: Pubkey,
    pub collateral_mint: Pubkey,
    pub nonce: u64,
    pub number: u64,
    pub token_decimals: u8,
    pub collateral_decimals: u8,
    pub created_at: i64,
    /// sha256 of the project text that the page shows.
    pub metadata_hash: [u8; 32],
    /// Copied from the config when the sale was made.
    pub platform_fee_bps: u16,
    pub settle_delay: u32,
    pub terms: Terms,

    /// One more for every event of this sale, so a reader notices a missing one.
    pub seq: u64,
    pub token_balance: u64,
    pub real_collateral: u64,
    pub claim_reserve: u64,
    pub claimed_tokens: u64,
    pub token_fees: u64,
    pub collateral_fees: u64,
    pub buy_volume: u128,
    pub sell_volume: u128,
    pub buy_count: u32,
    pub sell_count: u32,
    pub participants: u32,
    pub paused: bool,
    /// Set by the admin. The creator cannot lift it.
    pub paused_by_admin: bool,

    /// Zero until settled.
    pub settled_at: i64,
    pub liquidity_collateral: u64,
    pub liquidity_tokens: u64,
    pub paid_out: bool,
    pub dex_step: u8,
    pub dex_pool: Pubkey,
    pub dex_position: Pubkey,
    pub dex_position_mint: Pubkey,
    pub lp_unlocks_at: i64,
    /// One more for every change of the terms. A buyer names the version they have read.
    pub terms_version: u32,
    /// When the last pause ended. Zero if there was none.
    pub resumed_at: i64,
    pub reserved: [u8; 52],
}

impl Sale {
    pub fn pricing_collateral(&self) -> u128 {
        u128::from(self.real_collateral) + u128::from(self.terms.virtual_collateral)
    }

    /// Token and collateral weight at a moment, over the same denominator.
    pub fn weights(&self, now: i64) -> (u128, u128) {
        let t = &self.terms;
        math::weights_at(t.start_weight_bps, t.end_weight_bps, t.start_at, t.end_at, now)
    }

    pub fn open_for_trading(&self, now: i64) -> Result<()> {
        require!(now >= self.terms.start_at, SaleError::SaleNotStarted);
        require!(now < self.terms.end_at && self.settled_at == 0, SaleError::SaleEnded);
        require!(!self.paused && now >= self.resumed_at + RESUME_NOTICE, SaleError::SalePaused);
        Ok(())
    }

    /// True once nobody can create a sale at this address again.
    pub fn nonce_is_spent(&self, now: i64) -> bool {
        now > (self.nonce / 1_000) as i64 + NONCE_LIFE
    }

    pub fn is_settled(&self) -> bool {
        self.settled_at != 0
    }

    pub fn claims_open_at(&self) -> i64 {
        self.settled_at + i64::from(self.terms.claim_delay)
    }

    /// DEX part of the money that still has to leave through a pool.
    pub fn awaits_dex(&self) -> bool {
        self.terms.venue == VENUE_METEORA
            && self.liquidity_collateral > 0
            && self.liquidity_tokens > 0
            && self.dex_step != DEX_LOCKED
    }

    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    pub fn balances(&self) -> Balances {
        Balances {
            token_balance: self.token_balance,
            real_collateral: self.real_collateral,
            claim_reserve: self.claim_reserve,
            claimed_tokens: self.claimed_tokens,
            token_fees: self.token_fees,
            collateral_fees: self.collateral_fees,
        }
    }
}

/// The pool right after an instruction, carried by its event.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Balances {
    pub token_balance: u64,
    pub real_collateral: u64,
    pub claim_reserve: u64,
    pub claimed_tokens: u64,
    pub token_fees: u64,
    pub collateral_fees: u64,
}

#[account]
#[derive(InitSpace)]
pub struct Participant {
    pub bump: u8,
    pub sale: Pubkey,
    pub wallet: Pubkey,
    pub contributed: u64,
    pub returned: u64,
    pub bought: u64,
    pub sold: u64,
    pub claimed: u64,
    pub trades: u32,
    pub first_at: i64,
}

impl Participant {
    pub fn entitlement(&self) -> u64 {
        self.bought - self.sold
    }
}

#[macro_export]
macro_rules! sale_signer {
    ($sale:expr) => {
        &[
            $crate::state::SALE_SEED,
            $sale.token_mint.as_ref(),
            $sale.creator.as_ref(),
            &$sale.nonce.to_le_bytes(),
            &[$sale.bump],
        ]
    };
}
