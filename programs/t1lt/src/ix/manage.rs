use anchor_lang::prelude::*;

use crate::errors::SaleError;
use crate::events::*;
use crate::math;
use crate::state::*;

#[event_cpi]
#[derive(Accounts)]
pub struct SetPaused<'info> {
    pub authority: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut)]
    pub sale: Box<Account<'info, Sale>>,
}

/// Stops trading in one sale. Weights and the end time go on, so the price falls meanwhile. A creator
/// who could lift a pause, buy and stop the sale again within one transaction would have that price
/// alone. Hence the notice before trading opens again, and the gap before the next pause.
pub fn set_paused(ctx: Context<SetPaused>, paused: bool, reason: String) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let by = ctx.accounts.authority.key();
    let is_admin = by == ctx.accounts.config.admin;
    let sale = &mut ctx.accounts.sale;
    require!(is_admin || by == sale.creator, SaleError::NotCreator);
    require!(at >= sale.terms.start_at && at < sale.terms.end_at, SaleError::InvalidTransition);
    require!(paused != sale.paused, SaleError::InvalidTransition);
    require!(paused || is_admin || !sale.paused_by_admin, SaleError::NotAdmin);
    require!(reason.len() <= 200, SaleError::InvalidTerms);
    require!(!paused || is_admin || sale.resumed_at == 0 || at >= sale.resumed_at + PAUSE_GAP, SaleError::PausedTooSoon);
    if !paused {
        sale.resumed_at = at;
    }
    sale.paused = paused;
    sale.paused_by_admin = paused && by != sale.creator;
    let seq = sale.next_seq();
    emit_cpi!(PauseChanged { sale: ctx.accounts.sale.key(), seq, at, by, paused, reason });
    Ok(())
}

#[event_cpi]
#[derive(Accounts)]
pub struct Settle<'info> {
    pub authority: Signer<'info>,
    #[account(mut)]
    pub sale: Box<Account<'info, Sale>>,
}

/// Fixes the final split. The creator right after the end, anybody after the delay,
/// so buyers never depend on the creator coming back.
pub fn settle(ctx: Context<Settle>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let by = ctx.accounts.authority.key();
    let sale = &mut ctx.accounts.sale;
    require!(at >= sale.terms.end_at && !sale.is_settled(), SaleError::InvalidTransition);
    let open_to_all = at >= sale.terms.end_at + i64::from(sale.settle_delay);
    require!(by == sale.creator || open_to_all, SaleError::NotCreator);

    let terms = &sale.terms;
    let (num, den) = if terms.price_policy == PRICE_CUSTOM {
        (u128::from(terms.custom_price_num), u128::from(terms.custom_price_den))
    } else {
        let token_weight = u128::from(terms.end_weight_bps);
        (
            sale.pricing_collateral() * token_weight,
            u128::from(sale.token_balance) * (math::BPS - token_weight),
        )
    };
    let split = math::liquidity_split(sale.real_collateral, terms.liquidity_bps, terms.lp_token_reserve, num, den)
        .ok_or(SaleError::Overflow)?;
    sale.liquidity_collateral = split.collateral;
    sale.liquidity_tokens = split.tokens;
    sale.settled_at = at;
    sale.paused = false;
    sale.paused_by_admin = false;
    let seq = sale.next_seq();
    let sale = &ctx.accounts.sale;
    emit_cpi!(Settled {
        sale: sale.key(),
        seq,
        at,
        by,
        liquidity_collateral: sale.liquidity_collateral,
        liquidity_tokens: sale.liquidity_tokens,
        balances: sale.balances(),
    });
    Ok(())
}
