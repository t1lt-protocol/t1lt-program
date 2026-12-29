use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::errors::SaleError;
use crate::events::Claimed;
use crate::state::*;
use crate::transfer::send;
use crate::{math, sale_signer};

#[event_cpi]
#[derive(Accounts)]
pub struct Claim<'info> {
    pub wallet: Signer<'info>,
    #[account(mut, has_one = token_mint)]
    pub sale: Box<Account<'info, Sale>>,
    #[account(
        mut,
        seeds = [PARTICIPANT_SEED, sale.key().as_ref(), wallet.key().as_ref()],
        bump = participant.bump
    )]
    pub participant: Box<Account<'info, Participant>>,
    pub token_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [TOKEN_VAULT_SEED, sale.key().as_ref()], bump)]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = token_mint)]
    pub wallet_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(address = *token_mint.to_account_info().owner)]
    pub token_program: Interface<'info, TokenInterface>,
}

/// The claimed total only grows, so the same tokens cannot leave twice.
pub fn claim(ctx: Context<Claim>, amount: u64) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    require!(a.sale.is_settled() && at >= a.sale.claims_open_at(), SaleError::ClaimsNotOpen);
    let t = &a.sale.terms;
    let released = math::released(
        a.participant.entitlement(),
        t.initial_unlock_bps,
        t.cliff,
        t.vesting,
        a.sale.claims_open_at(),
        at,
    );
    let claimed_total = a.participant.claimed.checked_add(amount).ok_or(SaleError::Overflow)?;
    require!(amount > 0 && claimed_total <= released, SaleError::NothingToClaim);

    a.participant.claimed = claimed_total;
    a.sale.claim_reserve -= amount;
    a.sale.claimed_tokens += amount;
    let seq = a.sale.next_seq();
    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    send(&a.token_program, &a.token_mint, &a.token_vault, &a.wallet_token, owner, amount, Some(signer))?;

    emit_cpi!(Claimed {
        sale: ctx.accounts.sale.key(),
        seq,
        at,
        wallet: ctx.accounts.wallet.key(),
        amount,
        claimed_total,
        balances: ctx.accounts.sale.balances(),
    });
    Ok(())
}

#[derive(Accounts)]
pub struct CloseParticipant<'info> {
    #[account(mut, address = participant.wallet @ SaleError::WrongAccount)]
    pub wallet: Signer<'info>,
    #[account(mut, close = wallet)]
    pub participant: Box<Account<'info, Participant>>,
    /// CHECK: address checked against the participant. Read below, it may be closed already.
    #[account(address = participant.sale @ SaleError::WrongAccount)]
    pub sale: UncheckedAccount<'info>,
}

/// Gives the rent of a finished position back. Not before settlement: the record also
/// counts towards the wallet cap.
pub fn close_participant(ctx: Context<CloseParticipant>) -> Result<()> {
    let info = ctx.accounts.sale.to_account_info();
    if info.owner == &crate::ID {
        let sale = Sale::try_deserialize(&mut &info.try_borrow_data()?[..])?;
        require!(sale.is_settled(), SaleError::InvalidTransition);
    }
    let person = &ctx.accounts.participant;
    require!(person.claimed == person.entitlement(), SaleError::InvalidTransition);
    Ok(())
}
