use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, Burn, Mint, TokenAccount, TokenInterface};

use super::create::close_vault;
use crate::errors::SaleError;
use crate::events::*;
use crate::state::*;
use crate::transfer::send;
use crate::{math, sale_signer};

#[event_cpi]
#[derive(Accounts)]
pub struct PayOut<'info> {
    #[account(mut, address = sale.creator @ SaleError::NotCreator)]
    pub creator: Signer<'info>,
    #[account(mut, has_one = token_mint, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    #[account(mut)]
    pub token_mint: Box<InterfaceAccount<'info, Mint>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [TOKEN_VAULT_SEED, sale.key().as_ref()], bump)]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = token_mint)]
    pub creator_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint)]
    pub creator_collateral: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(address = *token_mint.to_account_info().owner)]
    pub token_program: Interface<'info, TokenInterface>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
}

/// Treasury collateral, unsold tokens and the unused part of the DEX reserve, once.
/// The DEX part of the collateral stays until it goes into a pool, unless the creator
/// announced from the start that the pool is made by hand.
pub fn pay_out(ctx: Context<PayOut>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    require!(a.sale.is_settled() && !a.sale.paid_out, SaleError::InvalidTransition);
    let sale = &mut a.sale;
    sale.paid_out = true;
    let by_hand = sale.terms.venue == VENUE_MANUAL || sale.liquidity_collateral == 0 || sale.liquidity_tokens == 0;
    let (dex_collateral, dex_tokens) = if by_hand { (0, 0) } else { (sale.liquidity_collateral, sale.liquidity_tokens) };
    let collateral = sale.real_collateral - dex_collateral;
    let leftover = sale.terms.lp_token_reserve - dex_tokens;
    let unsold = sale.token_balance + sale.token_fees;
    let (back, burned, locked) = match sale.terms.unsold_policy {
        UNSOLD_BURN => (0, unsold, 0),
        UNSOLD_LOCK => (0, 0, unsold),
        _ => (unsold, 0, 0),
    };
    let tokens = back + leftover;
    let seq = sale.next_seq();

    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    send(&a.collateral_program, &a.collateral_mint, &a.collateral_vault, &a.creator_collateral, owner.clone(), collateral, Some(signer))?;
    send(&a.token_program, &a.token_mint, &a.token_vault, &a.creator_token, owner.clone(), tokens, Some(signer))?;
    if burned > 0 {
        let accounts = Burn {
            mint: a.token_mint.to_account_info(),
            from: a.token_vault.to_account_info(),
            authority: owner,
        };
        token_interface::burn(CpiContext::new_with_signer(a.token_program.key(), accounts, &[signer]), burned)?;
    }
    emit_cpi!(PaidOut { sale: ctx.accounts.sale.key(), seq, at, collateral, tokens, burned, locked });
    Ok(())
}

#[event_cpi]
#[derive(Accounts)]
pub struct CollectFees<'info> {
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint, token::authority = config.fee_authority)]
    pub platform_collateral: Option<Box<InterfaceAccount<'info, TokenAccount>>>,
    /// The same account as the platform's when the platform itself runs the sale.
    #[account(mut, dup, token::mint = collateral_mint, token::authority = sale.creator)]
    pub creator_collateral: Option<Box<InterfaceAccount<'info, TokenAccount>>>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
}

/// Anybody may send this. The money can only go to the two owners.
pub fn collect_fees(ctx: Context<CollectFees>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    let total = a.sale.collateral_fees;
    require!(total > 0, SaleError::ZeroAmount);
    let platform = (u128::from(total) * u128::from(a.sale.platform_fee_bps) / math::BPS) as u64;
    let creator = total - platform;
    a.sale.collateral_fees = 0;
    let seq = a.sale.next_seq();
    let signer: &[&[u8]] = sale_signer!(a.sale);
    for (amount, to) in [(platform, &a.platform_collateral), (creator, &a.creator_collateral)] {
        if amount > 0 {
            let to = to.as_ref().ok_or(SaleError::WrongAccount)?;
            send(&a.collateral_program, &a.collateral_mint, &a.collateral_vault, to, a.sale.to_account_info(), amount, Some(signer))?;
        }
    }
    emit_cpi!(FeesCollected { sale: ctx.accounts.sale.key(), seq, at, platform, creator });
    Ok(())
}

#[event_cpi]
#[derive(Accounts)]
pub struct ReleaseLiquidity<'info> {
    #[account(address = config.admin @ SaleError::NotAdmin)]
    pub admin: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(address = sale.creator @ SaleError::NotCreator)]
    pub creator: Signer<'info>,
    #[account(mut, has_one = token_mint, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    pub token_mint: Box<InterfaceAccount<'info, Mint>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [TOKEN_VAULT_SEED, sale.key().as_ref()], bump)]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = token_mint, token::authority = creator)]
    pub creator_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint, token::authority = creator)]
    pub creator_collateral: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(address = *token_mint.to_account_info().owner)]
    pub token_program: Interface<'info, TokenInterface>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
}

/// Way out when no DEX pool can be made at all. Needs both signatures and a month of waiting,
/// so neither side can take the promised liquidity alone.
pub fn release_liquidity(ctx: Context<ReleaseLiquidity>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    let sale = &mut a.sale;
    let ready = sale.paid_out && sale.awaits_dex() && sale.dex_step == DEX_NONE && at >= sale.settled_at + RELEASE_DELAY;
    require!(ready, SaleError::InvalidTransition);
    let (collateral, tokens) = (sale.liquidity_collateral, sale.liquidity_tokens);
    sale.liquidity_collateral = 0;
    sale.liquidity_tokens = 0;
    let seq = sale.next_seq();
    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    send(&a.collateral_program, &a.collateral_mint, &a.collateral_vault, &a.creator_collateral, owner.clone(), collateral, Some(signer))?;
    send(&a.token_program, &a.token_mint, &a.token_vault, &a.creator_token, owner, tokens, Some(signer))?;
    emit_cpi!(PaidOut { sale: ctx.accounts.sale.key(), seq, at, collateral, tokens, burned: 0, locked: 0 });
    Ok(())
}

/// Closes a sale that owes nobody anything. Returns the rent and whatever dust is left.
pub fn close_sale(ctx: Context<PayOut>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let sale = &mut ctx.accounts.sale;
    let locked = sale.terms.unsold_policy == UNSOLD_LOCK && sale.token_balance + sale.token_fees > 0;
    let done = sale.paid_out && sale.claim_reserve == 0 && sale.collateral_fees == 0 && !sale.awaits_dex() && !locked && sale.nonce_is_spent(at);
    require!(done, SaleError::InvalidTransition);
    let seq = sale.next_seq();
    emit_cpi!(SaleClosed { sale: ctx.accounts.sale.key(), seq, at });

    let a = ctx.accounts;
    close_vault(&a.sale, &a.token_vault, &a.creator_token, &a.token_mint, &a.token_program, &a.creator)?;
    close_vault(&a.sale, &a.collateral_vault, &a.creator_collateral, &a.collateral_mint, &a.collateral_program, &a.creator)?;
    a.sale.close(a.creator.to_account_info())
}
