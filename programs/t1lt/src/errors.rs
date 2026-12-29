use anchor_lang::prelude::*;

/// Names follow `src/engine/errors.ts`, so the page can show its own sentence for each.
#[error_code]
pub enum SaleError {
    #[msg("This sale has not started yet")]
    SaleNotStarted,
    #[msg("This sale has ended")]
    SaleEnded,
    #[msg("Trading is paused")]
    SalePaused,
    #[msg("This sale is Buy Only")]
    SellDisabled,
    #[msg("Enter an amount above zero")]
    ZeroAmount,
    #[msg("This amount is too small to return anything")]
    ZeroOutput,
    #[msg("Below the minimum contribution")]
    BelowMinimumContribution,
    #[msg("Above the maximum for one purchase")]
    AboveMaximumContribution,
    #[msg("Past the wallet cap of this sale")]
    WalletCapExceeded,
    #[msg("This wallet is not on the allowlist")]
    NotAllowlisted,
    #[msg("Only tokens bought in this sale can be sold back")]
    ExceedsEntitlement,
    #[msg("Not enough real collateral in the pool")]
    InsufficientRealCollateral,
    #[msg("The price moved past the minimum received")]
    SlippageExceeded,
    #[msg("The deadline has passed")]
    DeadlineExceeded,
    #[msg("Terms cannot change after the sale starts")]
    TermsLocked,
    #[msg("These sale terms are not valid")]
    InvalidTerms,
    #[msg("Not available in the current state")]
    InvalidTransition,
    #[msg("Claims are not open yet")]
    ClaimsNotOpen,
    #[msg("Nothing is claimable right now")]
    NothingToClaim,
    #[msg("Only the creator can do this")]
    NotCreator,
    #[msg("Only the admin can do this")]
    NotAdmin,
    #[msg("This collateral is not supported")]
    UnsupportedCollateral,
    #[msg("This token has an extension that is not supported")]
    UnsupportedMint,
    #[msg("This account does not belong here")]
    WrongAccount,
    #[msg("Amounts do not add up")]
    Overflow,
    #[msg("This DEX setting cannot be used")]
    UnsupportedDexConfig,
    #[msg("The DEX pool would not open at the agreed price")]
    WrongDexPrice,
    #[msg("The terms changed since this page read them")]
    TermsChanged,
    #[msg("A sale stays open for ten minutes after a pause")]
    PausedTooSoon,
    #[msg("This token can still be frozen by somebody")]
    FreezableMint,
    #[msg("This DEX pool does not trade yet")]
    DexPoolNotOpen,
}
