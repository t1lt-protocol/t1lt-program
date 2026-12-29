use anchor_lang::prelude::*;
use anchor_lang::solana_program::instruction::{AccountMeta, Instruction};
use anchor_lang::solana_program::program::invoke_signed;
use anchor_spl::token_2022::Token2022;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::errors::SaleError;
use crate::events::*;
use crate::sale_signer;
use crate::state::*;
use crate::transfer::send;

/// Meteora DAMM v2.
const CP_AMM: Pubkey = pubkey!("cpamdpZCGKUy5JxQXB4dcpGPiikHawvSWAd6mEn1sGG");

const INITIALIZE_POOL: [u8; 8] = [95, 180, 10, 172, 84, 174, 232, 40];
const LOCK_POSITION: [u8; 8] = [227, 62, 2, 252, 247, 10, 171, 185];
const CONFIG_DISCRIMINATOR: [u8; 8] = [155, 12, 170, 224, 30, 250, 204, 130];
const FULL_RANGE: (u128, u128) = (4_295_048_016, 79_226_673_521_066_979_257_578_248_091);
const CREATE_POSITION: [u8; 8] = [48, 215, 197, 153, 96, 203, 180, 133];
const ADD_LIQUIDITY: [u8; 8] = [181, 157, 89, 67, 143, 182, 52, 72];
/// 1%, in parts of 10^9. Anybody may open the pool after the delay, so nobody can pick a dear one.
const MAX_POOL_FEE: u64 = 10_000_000;
/// Offsets in the DEX's pool account: the first mint, and when trading opens.
const POOL_MINT_A: usize = 168;
const POOL_OPENS_AT: usize = 472;

/// Only public, static, full range settings that count time in seconds and charge one flat fee.
/// The price check below relies on the full range, the lock on seconds.
fn check_dex_config(info: &AccountInfo) -> Result<()> {
    require_keys_eq!(*info.owner, CP_AMM, SaleError::UnsupportedDexConfig);
    let data = info.try_borrow_data()?;
    require!(data.len() >= 264 && data[..8] == CONFIG_DISCRIMINATOR, SaleError::UnsupportedDexConfig);
    let number = |at: usize| u128::from_le_bytes(data[at..at + 16].try_into().unwrap());
    let fee = u64::from_le_bytes(data[72..80].try_into().unwrap());
    let ok = data[8..72] == [0; 64]
        && fee <= MAX_POOL_FEE
        && data[80..104] == [0; 24]
        && data[200] == 1
        && data[202] == 0
        && (number(216), number(232)) == FULL_RANGE;
    require!(ok, SaleError::UnsupportedDexConfig);
    Ok(())
}

#[event_cpi]
#[derive(Accounts)]
pub struct CreateDexPool<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, has_one = token_mint, has_one = collateral_mint)]
    pub sale: Box<Account<'info, Sale>>,
    pub token_mint: Box<InterfaceAccount<'info, Mint>>,
    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, seeds = [TOKEN_VAULT_SEED, sale.key().as_ref()], bump)]
    pub token_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, seeds = [COLLATERAL_VAULT_SEED, sale.key().as_ref()], bump)]
    pub collateral_vault: Box<InterfaceAccount<'info, TokenAccount>>,
    /// The DEX takes the deposit from the payer, so the money passes through these within this instruction.
    #[account(mut, token::mint = token_mint, token::authority = payer)]
    pub payer_token: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = collateral_mint, token::authority = payer)]
    pub payer_collateral: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub position_mint: Signer<'info>,
    /// CHECK: checked by the DEX.
    #[account(mut)]
    pub position_account: UncheckedAccount<'info>,
    /// CHECK: checked in `check_dex_config`.
    pub dex_config: UncheckedAccount<'info>,
    /// CHECK: checked by the DEX.
    pub pool_authority: UncheckedAccount<'info>,
    /// CHECK: checked by the DEX.
    #[account(mut)]
    pub pool: UncheckedAccount<'info>,
    /// CHECK: checked by the DEX.
    #[account(mut)]
    pub position: UncheckedAccount<'info>,
    /// CHECK: checked by the DEX.
    #[account(mut)]
    pub pool_token_vault: UncheckedAccount<'info>,
    /// CHECK: checked by the DEX.
    #[account(mut)]
    pub pool_collateral_vault: UncheckedAccount<'info>,
    #[account(address = *token_mint.to_account_info().owner)]
    pub token_program: Interface<'info, TokenInterface>,
    #[account(address = *collateral_mint.to_account_info().owner)]
    pub collateral_program: Interface<'info, TokenInterface>,
    pub token_2022_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
    /// CHECK: checked by the DEX.
    pub dex_event_authority: UncheckedAccount<'info>,
    /// CHECK: address checked.
    #[account(address = CP_AMM)]
    pub dex_program: UncheckedAccount<'info>,
}

/// The creator right after settlement, anybody after the delay.
fn may_migrate(sale: &Sale, who: &Pubkey, now: i64) -> Result<()> {
    require!(sale.is_settled(), SaleError::InvalidTransition);
    let open_to_all = now >= sale.settled_at + i64::from(sale.settle_delay);
    require!(*who == sale.creator || open_to_all, SaleError::NotCreator);
    Ok(())
}

/// Within 0.1%, or two base units for very small amounts.
fn close_to(used: u64, target: u64) -> bool {
    used <= target && target - used <= (target / 1_000).max(2)
}

/// Opens the pool with the amounts fixed at settlement. The sale itself owns the position.
/// Liquidity and price come from the client. The pool has the full price range, so taking
/// both amounts almost whole is only possible at the agreed price.
pub fn create_dex_pool(ctx: Context<CreateDexPool>, liquidity: u128, sqrt_price: u128) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    may_migrate(&a.sale, a.payer.key, at)?;
    require!(a.sale.awaits_dex() && a.sale.dex_step == DEX_NONE, SaleError::InvalidTransition);
    check_dex_config(&a.dex_config)?;

    let (tokens, collateral) = (a.sale.liquidity_tokens, a.sale.liquidity_collateral);
    let before = (a.payer_token.amount, a.payer_collateral.amount);
    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    send(&a.token_program, &a.token_mint, &a.token_vault, &a.payer_token, owner.clone(), tokens, Some(signer))?;
    send(&a.collateral_program, &a.collateral_mint, &a.collateral_vault, &a.payer_collateral, owner.clone(), collateral, Some(signer))?;

    let mut data = Vec::with_capacity(41);
    data.extend_from_slice(&INITIALIZE_POOL);
    data.extend_from_slice(&liquidity.to_le_bytes());
    data.extend_from_slice(&sqrt_price.to_le_bytes());
    data.push(0); // Trading in the pool opens at once.
    let accounts = [
        (owner, false, false),
        (a.position_mint.to_account_info(), true, true),
        (a.position_account.to_account_info(), true, false),
        (a.payer.to_account_info(), true, true),
        (a.dex_config.to_account_info(), false, false),
        (a.pool_authority.to_account_info(), false, false),
        (a.pool.to_account_info(), true, false),
        (a.position.to_account_info(), true, false),
        (a.token_mint.to_account_info(), false, false),
        (a.collateral_mint.to_account_info(), false, false),
        (a.pool_token_vault.to_account_info(), true, false),
        (a.pool_collateral_vault.to_account_info(), true, false),
        (a.payer_token.to_account_info(), true, false),
        (a.payer_collateral.to_account_info(), true, false),
        (a.token_program.to_account_info(), false, false),
        (a.collateral_program.to_account_info(), false, false),
        (a.token_2022_program.to_account_info(), false, false),
        (a.system_program.to_account_info(), false, false),
        (a.dex_event_authority.to_account_info(), false, false),
        (a.dex_program.to_account_info(), false, false),
    ];
    call_dex(data, &accounts, None)?;

    a.payer_token.reload()?;
    a.payer_collateral.reload()?;
    let left_tokens = a.payer_token.amount.checked_sub(before.0).ok_or(SaleError::WrongDexPrice)?;
    let left_collateral = a.payer_collateral.amount.checked_sub(before.1).ok_or(SaleError::WrongDexPrice)?;
    let used_tokens = tokens.checked_sub(left_tokens).ok_or(SaleError::WrongDexPrice)?;
    let used_collateral = collateral.checked_sub(left_collateral).ok_or(SaleError::WrongDexPrice)?;
    require!(close_to(used_tokens, tokens) && close_to(used_collateral, collateral), SaleError::WrongDexPrice);
    let payer = a.payer.to_account_info();
    send(&a.token_program, &a.token_mint, &a.payer_token, &a.token_vault, payer.clone(), left_tokens, None)?;
    send(&a.collateral_program, &a.collateral_mint, &a.payer_collateral, &a.collateral_vault, payer, left_collateral, None)?;

    let event = record_pool(a, at, used_tokens, used_collateral);
    emit_cpi!(event);
    Ok(())
}

/// For a pool that somebody opened before the sale could. Each DEX setting has only one pool per pair,
/// so without this a stranger could keep the promised liquidity out for a few cents.
/// The deposit goes in only at the agreed price. Whoever calls this trades the pool there first.
pub fn join_dex_pool<'info>(ctx: Context<'info, CreateDexPool<'info>>, liquidity: u128) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    may_migrate(&a.sale, a.payer.key, at)?;
    require!(a.sale.awaits_dex() && a.sale.dex_step == DEX_NONE, SaleError::InvalidTransition);
    check_dex_config(&a.dex_config)?;
    let (token, money) = (a.token_mint.key(), a.collateral_mint.key());
    let (high, low) = if token > money { (token, money) } else { (money, token) };
    let seeds: [&[u8]; 4] = [b"pool", a.dex_config.key.as_ref(), high.as_ref(), low.as_ref()];
    require_keys_eq!(a.pool.key(), Pubkey::find_program_address(&seeds, &CP_AMM).0, SaleError::WrongAccount);
    // The opener chose which of the two comes first, and when trading opens. Liquidity in a pool that
    // opens in a month would be out of reach for the buyers until then.
    let token_first = {
        let data = a.pool.try_borrow_data()?;
        require!(*a.pool.owner == CP_AMM && data.len() >= POOL_OPENS_AT + 8, SaleError::WrongAccount);
        let opens_at = u64::from_le_bytes(data[POOL_OPENS_AT..POOL_OPENS_AT + 8].try_into().unwrap());
        require!(opens_at <= at as u64, SaleError::DexPoolNotOpen);
        data[POOL_MINT_A..POOL_MINT_A + 32] == token.to_bytes()
    };

    let owner = a.sale.to_account_info();
    let accounts = [
        (owner.clone(), false, false),
        (a.position_mint.to_account_info(), true, true),
        (a.position_account.to_account_info(), true, false),
        (a.pool.to_account_info(), true, false),
        (a.position.to_account_info(), true, false),
        (a.pool_authority.to_account_info(), false, false),
        (a.payer.to_account_info(), true, true),
        (a.token_2022_program.to_account_info(), false, false),
        (a.system_program.to_account_info(), false, false),
        (a.dex_event_authority.to_account_info(), false, false),
        (a.dex_program.to_account_info(), false, false),
    ];
    call_dex(CREATE_POSITION.to_vec(), &accounts, None)?;

    let (tokens, collateral) = (a.sale.liquidity_tokens, a.sale.liquidity_collateral);
    let before = (a.token_vault.amount, a.collateral_vault.amount);
    let in_order = |token: AccountInfo<'info>, money: AccountInfo<'info>| if token_first { [token, money] } else { [money, token] };
    let [from_a, from_b] = in_order(a.token_vault.to_account_info(), a.collateral_vault.to_account_info());
    let [vault_a, vault_b] = in_order(a.pool_token_vault.to_account_info(), a.pool_collateral_vault.to_account_info());
    let [mint_a, mint_b] = in_order(a.token_mint.to_account_info(), a.collateral_mint.to_account_info());
    let [program_a, program_b] = in_order(a.token_program.to_account_info(), a.collateral_program.to_account_info());
    let (most_a, most_b) = if token_first { (tokens, collateral) } else { (collateral, tokens) };
    let mut data = Vec::with_capacity(40);
    data.extend_from_slice(&ADD_LIQUIDITY);
    data.extend_from_slice(&liquidity.to_le_bytes());
    data.extend_from_slice(&most_a.to_le_bytes());
    data.extend_from_slice(&most_b.to_le_bytes());
    let accounts = [
        (a.pool.to_account_info(), true, false),
        (a.position.to_account_info(), true, false),
        (from_a, true, false),
        (from_b, true, false),
        (vault_a, true, false),
        (vault_b, true, false),
        (mint_a, false, false),
        (mint_b, false, false),
        (a.position_account.to_account_info(), false, false),
        (owner, false, true),
        (program_a, false, false),
        (program_b, false, false),
        (a.dex_event_authority.to_account_info(), false, false),
        (a.dex_program.to_account_info(), false, false),
    ];
    let signer: &[&[u8]] = sale_signer!(a.sale);
    call_dex(data, &accounts, Some(signer))?;

    a.token_vault.reload()?;
    a.collateral_vault.reload()?;
    let used_tokens = before.0.checked_sub(a.token_vault.amount).ok_or(SaleError::WrongDexPrice)?;
    let used_collateral = before.1.checked_sub(a.collateral_vault.amount).ok_or(SaleError::WrongDexPrice)?;
    require!(close_to(used_tokens, tokens) && close_to(used_collateral, collateral), SaleError::WrongDexPrice);
    let event = record_pool(a, at, used_tokens, used_collateral);
    emit_cpi!(event);
    Ok(())
}

fn record_pool(a: &mut CreateDexPool, at: i64, tokens: u64, collateral: u64) -> DexPoolCreated {
    let sale = &mut a.sale;
    sale.dex_step = DEX_POOL_CREATED;
    sale.dex_pool = a.pool.key();
    sale.dex_position = a.position.key();
    sale.dex_position_mint = a.position_mint.key();
    let seq = sale.next_seq();
    DexPoolCreated { sale: sale.key(), seq, at, pool: sale.dex_pool, position: sale.dex_position, collateral, tokens }
}

#[event_cpi]
#[derive(Accounts)]
pub struct LockLiquidity<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut, has_one = dex_pool, has_one = dex_position, has_one = dex_position_mint)]
    pub sale: Box<Account<'info, Sale>>,
    /// CHECK: address checked against the sale.
    pub dex_pool: UncheckedAccount<'info>,
    /// CHECK: address checked against the sale.
    #[account(mut)]
    pub dex_position: UncheckedAccount<'info>,
    pub dex_position_mint: Box<InterfaceAccount<'info, Mint>>,
    #[account(mut, token::mint = dex_position_mint, token::authority = sale)]
    pub position_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut, token::mint = dex_position_mint, token::authority = sale.creator)]
    pub creator_position_account: Box<InterfaceAccount<'info, TokenAccount>>,
    #[account(mut)]
    pub vesting: Signer<'info>,
    #[account(address = *dex_position_mint.to_account_info().owner)]
    pub token_2022_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
    /// CHECK: checked by the DEX.
    pub dex_event_authority: UncheckedAccount<'info>,
    /// CHECK: address checked.
    #[account(address = CP_AMM)]
    pub dex_program: UncheckedAccount<'info>,
}

/// Locks the whole position in the DEX until the promised date, then hands the position to the
/// creator. The DEX itself refuses to release the liquidity earlier.
pub fn lock_liquidity(ctx: Context<LockLiquidity>) -> Result<()> {
    let at = Clock::get()?.unix_timestamp;
    let a = &mut *ctx.accounts;
    may_migrate(&a.sale, a.payer.key, at)?;
    require!(a.sale.dex_step == DEX_POOL_CREATED, SaleError::InvalidTransition);
    let signer: &[&[u8]] = sale_signer!(a.sale);
    let owner = a.sale.to_account_info();
    let unlocks_at = at + i64::from(a.sale.terms.lp_lock);
    if a.sale.terms.lp_lock > 0 {
        // Position: discriminator, pool, nft mint, two fee checkpoints of 32, two pending fees of 8, unlocked liquidity.
        let liquidity = {
            let data = a.dex_position.try_borrow_data()?;
            u128::from_le_bytes(data[UNLOCKED_LIQUIDITY..UNLOCKED_LIQUIDITY + 16].try_into().unwrap())
        };
        let mut data = Vec::with_capacity(8 + 9 + 8 + 16 + 16 + 2);
        data.extend_from_slice(&LOCK_POSITION);
        data.push(1);
        data.extend_from_slice(&(unlocks_at as u64).to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        data.extend_from_slice(&liquidity.to_le_bytes());
        data.extend_from_slice(&0u128.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        let accounts = [
            (a.dex_pool.to_account_info(), false, false),
            (a.dex_position.to_account_info(), true, false),
            (a.vesting.to_account_info(), true, true),
            (a.position_account.to_account_info(), false, false),
            (owner.clone(), false, true),
            (a.payer.to_account_info(), true, true),
            (a.system_program.to_account_info(), false, false),
            (a.dex_event_authority.to_account_info(), false, false),
            (a.dex_program.to_account_info(), false, false),
        ];
        call_dex(data, &accounts, Some(signer))?;
        let data = a.dex_position.try_borrow_data()?;
        let left = u128::from_le_bytes(data[UNLOCKED_LIQUIDITY..UNLOCKED_LIQUIDITY + 16].try_into().unwrap());
        require!(left == 0 && liquidity > 0, SaleError::InvalidTransition);
    }
    send(&a.token_2022_program, &a.dex_position_mint, &a.position_account, &a.creator_position_account, owner, 1, Some(signer))?;

    let sale = &mut a.sale;
    sale.dex_step = DEX_LOCKED;
    sale.lp_unlocks_at = unlocks_at;
    let seq = sale.next_seq();
    emit_cpi!(LiquidityLocked {
        sale: ctx.accounts.sale.key(),
        seq,
        at,
        position: ctx.accounts.sale.dex_position,
        unlocks_at,
    });
    Ok(())
}

/// Offset in the DEX's position account.
const UNLOCKED_LIQUIDITY: usize = 8 + 32 + 32 + 32 + 32 + 8 + 8;

fn call_dex(data: Vec<u8>, accounts: &[(AccountInfo, bool, bool)], signer: Option<&[&[u8]]>) -> Result<()> {
    let metas = accounts
        .iter()
        .map(|(info, writable, signs)| AccountMeta { pubkey: *info.key, is_signer: *signs, is_writable: *writable })
        .collect();
    let infos: Vec<AccountInfo> = accounts.iter().map(|(info, _, _)| info.clone()).collect();
    let instruction = Instruction { program_id: CP_AMM, accounts: metas, data };
    invoke_signed(&instruction, &infos, &signer.into_iter().collect::<Vec<_>>())?;
    Ok(())
}
