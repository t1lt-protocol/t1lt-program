//! T1LT: liquidity bootstrapping pools.
//!
//! A creator deposits tokens. While the sale runs, the token weight moves from the start to the end
//! weight, and buyers trade against the pool at the weighted price. Bought tokens stay in the vault
//! until claims open. Rules and rounding follow the TypeScript engine in `src/engine`.

pub mod allowlist;
pub mod errors;
pub mod events;
pub mod ix;
pub mod math;
pub mod mints;
pub mod state;
pub mod transfer;

use anchor_lang::prelude::*;
use ix::*;
use state::Terms;

declare_id!("5MTnZhhcUHGXT4dzYWGiUSxuoU2i3W4Ug9cv3LFWDsa8");

#[program]
pub mod t1lt {
    use super::*;

    pub fn initialize_config(ctx: Context<InitializeConfig>, settings: ConfigSettings) -> Result<()> {
        ix::config::initialize_config(ctx, settings)
    }

    pub fn update_config(ctx: Context<UpdateConfig>, settings: ConfigSettings, next_admin: Option<Pubkey>) -> Result<()> {
        ix::config::update_config(ctx, settings, next_admin)
    }

    pub fn accept_admin(ctx: Context<AcceptAdmin>) -> Result<()> {
        ix::config::accept_admin(ctx)
    }

    pub fn create_sale(ctx: Context<CreateSale>, nonce: u64, metadata_hash: [u8; 32], terms: Terms) -> Result<()> {
        ix::create::create_sale(ctx, nonce, metadata_hash, terms)
    }

    pub fn update_terms(ctx: Context<ChangeSale>, terms: Terms) -> Result<()> {
        ix::create::update_terms(ctx, terms)
    }

    pub fn cancel_sale(ctx: Context<ChangeSale>) -> Result<()> {
        ix::create::cancel_sale(ctx)
    }

    pub fn set_metadata(ctx: Context<SetMetadata>, metadata_hash: [u8; 32]) -> Result<()> {
        ix::create::set_metadata(ctx, metadata_hash)
    }

    pub fn buy(ctx: Context<Buy>, amount_in: u64, minimum_out: u64, deadline: i64, terms_version: u32, proof: Vec<[u8; 32]>) -> Result<()> {
        ix::trade::buy(ctx, amount_in, minimum_out, deadline, terms_version, proof)
    }

    pub fn sell(ctx: Context<Sell>, amount_in: u64, minimum_out: u64, deadline: i64) -> Result<()> {
        ix::trade::sell(ctx, amount_in, minimum_out, deadline)
    }

    pub fn set_paused(ctx: Context<SetPaused>, paused: bool, reason: String) -> Result<()> {
        ix::manage::set_paused(ctx, paused, reason)
    }

    pub fn settle(ctx: Context<Settle>) -> Result<()> {
        ix::manage::settle(ctx)
    }

    pub fn claim(ctx: Context<Claim>, amount: u64) -> Result<()> {
        ix::claim::claim(ctx, amount)
    }

    pub fn close_participant(ctx: Context<CloseParticipant>) -> Result<()> {
        ix::claim::close_participant(ctx)
    }

    pub fn pay_out(ctx: Context<PayOut>) -> Result<()> {
        ix::payout::pay_out(ctx)
    }

    pub fn collect_fees(ctx: Context<CollectFees>) -> Result<()> {
        ix::payout::collect_fees(ctx)
    }

    pub fn create_dex_pool(ctx: Context<CreateDexPool>, liquidity: u128, sqrt_price: u128) -> Result<()> {
        ix::dex::create_dex_pool(ctx, liquidity, sqrt_price)
    }

    pub fn join_dex_pool<'info>(ctx: Context<'info, CreateDexPool<'info>>, liquidity: u128) -> Result<()> {
        ix::dex::join_dex_pool(ctx, liquidity)
    }

    pub fn lock_liquidity(ctx: Context<LockLiquidity>) -> Result<()> {
        ix::dex::lock_liquidity(ctx)
    }

    pub fn release_liquidity(ctx: Context<ReleaseLiquidity>) -> Result<()> {
        ix::payout::release_liquidity(ctx)
    }

    pub fn close_sale(ctx: Context<PayOut>) -> Result<()> {
        ix::payout::close_sale(ctx)
    }
}
