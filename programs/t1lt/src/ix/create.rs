use anchor_lang::prelude::*;
use anchor_spl::token_interface::{self, CloseAccount, Mint, TokenAccount, TokenInterface};

use crate::errors::SaleError;
use crate::events::*;
use crate::mints::check_sale_mint;
use crate::sale_signer;
use crate::state::*;
use crate::transfer::send;

#[event_cpi]
#[derive(Accounts)]
#[instruction(nonce: u64)]
pub struct CreateSale<'info> {
    #[account(mut)]
    pub creator: Signer<'info>,
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Box<Account<'info, Config>>,
    #[account(
        init,
        payer = creator,
        space = 8 + Sale::INIT_SPACE,
        seeds = [SALE_SEED, token_mint.key().as_ref(), creator.key().as_ref(), &nonce.to_le_bytes()],
        bump
    )]
    pub sale: Box<Account<'info, Sale>>,
    #[account(mint::token_program = token_program, constraint = token_mint.key() != collateral_mint.key() @ SaleError::InvalidTerms)]
    pub token_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        mint::token_program = collateral_program,
        constraint = collateral_mint.key() == anchor_spl::token::spl_token::native_mint::ID
            || collateral_mint.key() == config.usdc_mint @ SaleError::UnsupportedCollateral
    )]
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(
        init,
        payer = creator,
        seeds = [TOKEN_VAULT_SEED, sale.key().as_ref()],
        bump,
        token::mint = token_mint,
        token::authority = sale,
        token::token_program = token_program
    )]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(
        init,
        payer = creator,
        seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()],
        bump,
        token::mint = collateral_mint,
        token::authority = sale,
        token::token_program = collateral_program
    )]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = token_mint, token::token_program = token_program)]
    pub creator_token: Box<InterfaceAccount<'info, TokenAccount>>,
    /// Needed only when the creator puts in real collateral.
    #[account(mut, token::mint = collateral_mint, token::token_program = collateral_program)]
    pub creator_collateral: Option<Box<InterfaceAccount<'info, TokenAccount>>>,
    pub token_program: Interface<'info, TokenInterface>,
    pub collateral_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

pub fn create_sale(ctx: Context<CreateSale>, nonce: u64, metadata_hash: [u8; 32], terms: Terms) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    terms.validate(now)?;
    let made_at = (nonce / 1_000) as i64;
    require!(made_at <= now + NONCE_AHEAD && now <= made_at + NONCE_LIFE, SaleError::DeadlineExceeded);
    require!(!ctx.accounts.config.halted, SaleError::SalePaused);
    check_sale_mint(&ctx.accounts.token_mint)?;

    let a = &mut *ctx.accounts;
    a.config.sale_count += 1;
    a.sale.set_inner(Sale {
        bump: ctx.bumps.sale,
        creator: a.creator.key(),
        token_mint: a.token_mint.key(),
        collateral_mint: a.collateral_mint.key(),
        nonce,
        number: a.config.sale_count,
        token_decimals: a.token_mint.decimals,
        collateral_decimals: a.collateral_mint.decimals,
        created_at: now,
        metadata_hash,
        platform_fee_bps: a.config.platform_fee_bps,
        settle_delay: a.config.settle_delay,
        seq: 1,
        token_balance: terms.sale_allocation,
        real_collateral: terms.seed_collateral,
        claim_reserve: 0,
        claimed_tokens: 0,
        token_fees: 0,
        collateral_fees: 0,
        buy_volume: 0,
        sell_volume: 0,
        buy_count: 0,
        sell_count: 0,
        participants: 0,
        paused: false,
        paused_by_admin: false,
        settled_at: 0,
        liquidity_collateral: 0,
        liquidity_tokens: 0,
        paid_out: false,
        dex_step: DEX_NONE,
        dex_pool: Pubkey::default(),
        dex_position: Pubkey::default(),
        dex_position_mint: Pubkey::default(),
        lp_unlocks_at: 0,
        terms_version: 0,
        resumed_at: 0,
        reserved: [0; 52],
        terms,
    });

    let creator = a.creator.to_account_info();
    let deposit = a.sale.terms.deposit_tokens();
    send(&a.token_program, &a.token_mint, &a.creator_token, &a.token_vault, creator.clone(), deposit, None)?;
    let seed = a.sale.terms.seed_collateral;
    if seed > 0 {
        let from = a.creator_collateral.as_ref().ok_or(SaleError::WrongAccount)?;
        send(&a.collateral_program, &a.collateral_mint, from, &a.collateral_vault, creator, seed, None)?;
    }

    let sale = &a.sale;
    let event = SaleCreated {
        sale: sale.key(),
        seq: sale.seq,
        at: now,
        creator: sale.creator,
        token_mint: sale.token_mint,
        collateral_mint: sale.collateral_mint,
        number: sale.number,
        token_decimals: sale.token_decimals,
        collateral_decimals: sale.collateral_decimals,
        metadata_hash,
        platform_fee_bps: sale.platform_fee_bps,
        settle_delay: sale.settle_delay,
        terms: sale.terms.clone(),
    };
    emit_cpi!(event);
    Ok(())
}

/// Before the start. Both changes of terms and cancelling move deposits, so they share accounts.
#[event_cpi]
#[derive(Accounts)]
pub struct ChangeSale<'info> {
    #[account(mut, address = sale.creator @ SaleError::NotCreator)]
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

pub fn update_terms(ctx: Context<ChangeSale>, terms: Terms) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require!(now < ctx.accounts.sale.terms.start_at, SaleError::TermsLocked);
    terms.validate(now)?;

    let a = &mut *ctx.accounts;
    let old = a.sale.terms.clone();
    let creator = a.creator.to_account_info();
    let owner = a.sale.to_account_info();
    let signer: &[&[u8]] = sale_signer!(a.sale);

    let (before, after) = (old.deposit_tokens(), terms.deposit_tokens());
    let (program, mint) = (&a.token_program, &a.token_mint);
    if after > before {
        send(program, mint, &a.creator_token, &a.token_vault, creator.clone(), after - before, None)?;
    } else {
        send(program, mint, &a.token_vault, &a.creator_token, owner.clone(), before - after, Some(signer))?;
    }
    let (before, after) = (old.seed_collateral, terms.seed_collateral);
    let (program, mint) = (&a.collateral_program, &a.collateral_mint);
    if after > before {
        send(program, mint, &a.creator_collateral, &a.collateral_vault, creator, after - before, None)?;
    } else {
        send(program, mint, &a.collateral_vault, &a.creator_collateral, owner, before - after, Some(signer))?;
    }

    a.sale.token_balance = terms.sale_allocation;
    a.sale.real_collateral = terms.seed_collateral;
    a.sale.terms = terms.clone();
    a.sale.terms_version += 1;
    let seq = a.sale.next_seq();
    emit_cpi!(TermsChanged { sale: ctx.accounts.sale.key(), seq, at: now, terms });
    Ok(())
}

/// Everything goes back to the creator and the sale is gone, rent included.
pub fn cancel_sale(ctx: Context<ChangeSale>) -> Result<()> {
    let now = Clock::get()?.unix_timestamp;
    require!(now < ctx.accounts.sale.terms.start_at, SaleError::TermsLocked);
    require!(ctx.accounts.sale.nonce_is_spent(now), SaleError::InvalidTransition);
    let seq = ctx.accounts.sale.next_seq();
    emit_cpi!(SaleCancelled { sale: ctx.accounts.sale.key(), seq, at: now });

    let a = ctx.accounts;
    close_vault(&a.sale, &a.token_vault, &a.creator_token, &a.token_mint, &a.token_program, &a.creator)?;
    close_vault(&a.sale, &a.collateral_vault, &a.creator_collateral, &a.collateral_mint, &a.collateral_program, &a.creator)?;
    a.sale.close(a.creator.to_account_info())
}

/// Sends what is left to the creator and gives the rent back.
pub fn close_vault<'info>(
    sale: &Account<'info, Sale>,
    vault: &InterfaceAccount<'info, TokenAccount>,
    to: &InterfaceAccount<'info, TokenAccount>,
    mint: &InterfaceAccount<'info, Mint>,
    program: &Interface<'info, TokenInterface>,
    creator: &Signer<'info>,
) -> Result<()> {
    let signer: &[&[u8]] = sale_signer!(sale);
    send(program, mint, vault, to, sale.to_account_info(), vault.amount, Some(signer))?;
    let accounts = CloseAccount {
        account: vault.to_account_info(),
        destination: creator.to_account_info(),
        authority: sale.to_account_info(),
    };
    token_interface::close_account(CpiContext::new_with_signer(program.key(), accounts, &[signer]))
}

#[event_cpi]
#[derive(Accounts)]
pub struct SetMetadata<'info> {
    #[account(address = sale.creator @ SaleError::NotCreator)]
    pub creator: Signer<'info>,
    #[account(mut)]
    pub sale: Box<Account<'info, Sale>>,
}

/// Text, links and updates live off chain. The hash proves which text the creator signed.
pub fn set_metadata(ctx: Context<SetMetadata>, metadata_hash: [u8; 32]) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let sale = &mut ctx.accounts.sale;
    sale.metadata_hash = metadata_hash;
    let seq = sale.next_seq();
    emit_cpi!(MetadataChanged { sale: ctx.accounts.sale.key(), seq, at, metadata_hash });
    Ok(())
}
