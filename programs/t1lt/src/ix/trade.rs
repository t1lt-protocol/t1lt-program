use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::errors::SaleError;
use crate::events::Traded;
use crate::state::*;
use crate::transfer::send;
use crate::{allowlist, math, sale_signer};

#[event_cpi]
#[derive(Accounts)]
pub struct Buy<'info> {
    #[account(mut)]
    pub wallet: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    #[account(
        init_if_needed,
        payer = wallet,
        space = 8 + Participant::INIT_SPACE,
        seeds = [PARTICIPANT_SEED, sale.key().as_ref(), wallet.key().as_ref()],
        bump
    )]
    pub participant: Box<Account<'info, Participant>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint)]
    pub wallet_collateral: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

/// Checks run in the order of `assertTradeAllowed` in the engine, so both give the same reason.
/// `terms_version` ties the purchase to the terms the buyer has read, so a creator cannot swap them
/// in the last second before the start.
pub fn buy(ctx: Context<Buy>, amount_in: u64, minimum_out: u64, deadline: i64, terms_version: u32, proof: Vec<[u8; 32]>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require!(now <= deadline, SaleError::DeadlineExceeded);
    let a = &mut *ctx.accounts;
    a.sale.open_for_trading(now)?;
    require!(a.config.trading_open(now), SaleError::SalePaused);
    require!(terms_version == a.sale.terms_version, SaleError::TermsChanged);
    require!(amount_in > 0, SaleError::ZeroAmount);

    let terms = &a.sale.terms;
    if terms.allowlist_root != [0; 32] {
        let listed = proof.len() <= MAX_PROOF && allowlist::verify(&terms.allowlist_root, &a.wallet.key(), &proof);
        require!(listed, SaleError::NotAllowlisted);
    }
    require!(amount_in >= terms.min_contribution, SaleError::BelowMinimumContribution);
    require!(
        terms.max_contribution == 0 || amount_in <= terms.max_contribution,
        SaleError::AboveMaximumContribution
    );
    let contributed = a.participant.contributed.checked_add(amount_in).ok_or(SaleError::Overflow)?;
    require!(terms.wallet_cap == 0 || contributed <= terms.wallet_cap, SaleError::WalletCapExceeded);

    let (fee, net) = math::split_fee(amount_in, terms.swap_fee_bps);
    let (token_weight, collateral_weight) = a.sale.weights(now);
    let out = math::out_given_in(
        a.sale.pricing_collateral(),
        collateral_weight,
        u128::from(a.sale.token_balance),
        token_weight,
        net,
    ) as u64;
    require!(out > 0, SaleError::ZeroOutput);
    require!(out >= minimum_out, SaleError::SlippageExceeded);

    let person = &mut a.participant;
    if person.trades == 0 {
        person.bump = ctx.bumps.participant;
        person.sale = a.sale.key();
        person.wallet = a.wallet.key();
        person.first_at = now;
        a.sale.participants += 1;
    }
    person.trades += 1;
    person.contributed = contributed;
    person.bought = person.bought.checked_add(out).ok_or(SaleError::Overflow)?;

    let sale = &mut a.sale;
    sale.token_balance -= out;
    sale.real_collateral = sale.real_collateral.checked_add(net).ok_or(SaleError::Overflow)?;
    sale.collateral_fees = sale.collateral_fees.checked_add(fee).ok_or(SaleError::Overflow)?;
    sale.claim_reserve += out;
    sale.buy_volume += u128::from(amount_in);
    sale.buy_count += 1;
    let seq = sale.next_seq();

    let payer = a.wallet.to_account_info();
    send(&a.collateral_program, &a.collateral_mint, &a.wallet_collateral, &a.collateral_vault, payer, amount_in, None)?;

    emit_cpi!(Traded {
        sale: ctx.accounts.sale.key(),
        seq,
        at: now,
        wallet: ctx.accounts.wallet.key(),
        is_buy: true,
        amount_in,
        fee,
        amount_out: out,
        minimum_out,
        balances: ctx.accounts.sale.balances(),
    });
    Ok(())
}

#[event_cpi]
#[derive(Accounts)]
pub struct Sell<'info> {
    pub wallet: Signer<'info>,
    #[account(seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(mut, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    #[account(
        mut,
        seeds = [PARTICIPANT_SEED, sale.key().as_ref(), wallet.key().as_ref()],
        bump = participant.bump
    )]
    pub participant: Box<Account<'info, Participant>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint)]
    pub wallet_collateral: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
}

/// Bought tokens stay in the vault until claims open, so a sale back moves only collateral.
pub fn sell(ctx: Context<Sell>, amount_in: u64, minimum_out: u64, deadline: i64) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require!(now <= deadline, SaleError::DeadlineExceeded);
    let a = &mut *ctx.accounts;
    a.sale.open_for_trading(now)?;
    require!(a.config.trading_open(now), SaleError::SalePaused);
    require!(a.sale.terms.sell_enabled, SaleError::SellDisabled);
    require!(amount_in > 0, SaleError::ZeroAmount);
    require!(amount_in <= a.participant.entitlement(), SaleError::ExceedsEntitlement);

    let (fee, net) = math::split_fee(amount_in, a.sale.terms.swap_fee_bps);
    let (token_weight, collateral_weight) = a.sale.weights(now);
    let out = math::out_given_in(
        u128::from(a.sale.token_balance),
        token_weight,
        a.sale.pricing_collateral(),
        collateral_weight,
        net,
    );
    require!(out > 0, SaleError::ZeroOutput);
    // Virtual collateral is priced and never paid.
    require!(out <= u128::from(a.sale.real_collateral), SaleError::InsufficientRealCollateral);
    let out = out as u64;
    require!(out >= minimum_out, SaleError::SlippageExceeded);

    let person = &mut a.participant;
    person.trades += 1;
    person.sold += amount_in;
    person.returned = person.returned.checked_add(out).ok_or(SaleError::Overflow)?;

    let sale = &mut a.sale;
    sale.token_balance += net;
    sale.token_fees += fee;
    sale.real_collateral -= out;
    sale.claim_reserve -= amount_in;
    sale.sell_volume += u128::from(out);
    sale.sell_count += 1;
    let seq = sale.next_seq();

    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    send(&a.collateral_program, &a.collateral_mint, &a.collateral_vault, &a.wallet_collateral, owner, out, Some(signer))?;

    emit_cpi!(Traded {
        sale: ctx.accounts.sale.key(),
        seq,
        at: now,
        wallet: ctx.accounts.wallet.key(),
        is_buy: false,
        amount_in,
        fee,
        amount_out: out,
        minimum_out,
        balances: ctx.accounts.sale.balances(),
    });
    Ok(())
}
