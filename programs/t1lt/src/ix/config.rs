use anchor_lang::prelude::*;
use anchor_spl::token_interface::Mint;

use crate::errors::SaleError;
use crate::math::BPS;
use crate::program::T1lt;
use crate::state::*;

#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct ConfigSettings {
    pub fee_authority: Pubkey,
    pub platform_fee_bps: u16,
    pub settle_delay: u32,
    pub halted: bool,
}

impl ConfigSettings {
    fn write(self, config: &mut Config) -> Result<()> {
        require!(
            u128::from(self.platform_fee_bps) <= BPS && self.settle_delay <= MAX_SETTLE_DELAY,
            SaleError::InvalidTerms
        );
        config.fee_authority = self.fee_authority;
        config.platform_fee_bps = self.platform_fee_bps;
        config.settle_delay = self.settle_delay;
        config.halted = self.halted;
        Ok(())
    }
}

/// Only the program's upgrade authority can set up the config, so nobody gets there first.
#[derive(Accounts)]
pub struct InitializeConfig<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,
    #[account(init, payer = admin, space = 8 + Config::INIT_SPACE, seeds = [CONFIG_SEED], bump)]
    pub config: Account<'info, Config>,
    pub usdc_mint: InterfaceAccount<'info, Mint>,
    #[account(constraint = program.programdata_address()? == Some(program_data.key()) @ SaleError::WrongAccount)]
    pub program: Program<'info, T1lt>,
    #[account(constraint = program_data.upgrade_authority_address == Some(admin.key()) @ SaleError::NotAdmin)]
    pub program_data: Account<'info, ProgramData>,
    pub system_program: Program<'info, System>,
}

pub fn initialize_config(ctx: Context<InitializeConfig>, settings: ConfigSettings) -> Result<()> {
    let config = &mut ctx.accounts.config;
    config.bump = ctx.bumps.config;
    config.admin = ctx.accounts.admin.key();
    config.usdc_mint = ctx.accounts.usdc_mint.key();
    settings.write(config)
}

#[derive(Accounts)]
pub struct UpdateConfig<'info> {
    #[account(address = config.admin @ SaleError::NotAdmin)]
    pub admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, Config>,
}

/// Running sales keep the fee split and the delay they were created with.
pub fn update_config(ctx: Context<UpdateConfig>, settings: ConfigSettings, next_admin: Option<Pubkey>) -> Result<()> {
    let config = &mut ctx.accounts.config;
    if let Some(next) = next_admin {
        config.pending_admin = next;
    }
    if config.halted && !settings.halted {
        config.resumed_at = Clock::get()?.unix_timestamp;
    }
    settings.write(config)
}

#[derive(Accounts)]
pub struct AcceptAdmin<'info> {
    #[account(address = config.pending_admin @ SaleError::NotAdmin)]
    pub next_admin: Signer<'info>,
    #[account(mut, seeds = [CONFIG_SEED], bump = config.bump)]
    pub config: Account<'info, Config>,
}

pub fn accept_admin(ctx: Context<AcceptAdmin>) -> Result<()> {
    let config = &mut ctx.accounts.config;
    config.admin = config.pending_admin;
    config.pending_admin = Pubkey::default();
    Ok(())
}
