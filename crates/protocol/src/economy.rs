//! 经济规则：金额都用整数；地图可覆盖默认值；居民初始现金取 `starting_balance`（默认 0），
//! 入住时发放。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BankRules {
    pub enabled: bool,
    pub deposit_daily_percent: f64,
    pub loan_daily_percent: f64,
    pub credit_limit: i64,
}

impl Default for BankRules {
    fn default() -> Self {
        Self {
            enabled: true,
            deposit_daily_percent: 0.5,
            loan_daily_percent: 1.0,
            credit_limit: 100,
        }
    }
}

impl BankRules {
    pub fn validate(&self) -> Result<(), String> {
        if !self.deposit_daily_percent.is_finite()
            || !self.loan_daily_percent.is_finite()
            || !(0.0..=100.0).contains(&self.deposit_daily_percent)
            || !(0.0..=100.0).contains(&self.loan_daily_percent)
            || self.credit_limit < 0
        {
            return Err("银行利率或额度无效".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyRules {
    pub currency: String,
    pub starting_balance: i64,
    pub treasury: i64,
    pub price_multiplier: f64,
    pub tax_percent: f64,
    pub wage_per_labor_minute: i64,
    pub bank: BankRules,
}

impl Default for EconomyRules {
    fn default() -> Self {
        Self {
            currency: "币".into(),
            starting_balance: 0,
            treasury: 200,
            price_multiplier: 1.0,
            tax_percent: 10.0,
            wage_per_labor_minute: 1,
            bank: BankRules::default(),
        }
    }
}

impl EconomyRules {
    pub fn validate(&self) -> Result<(), String> {
        if self.currency.trim().is_empty() {
            return Err("货币名不能为空".into());
        }
        if self.starting_balance < 0 || self.treasury < 0 || self.wage_per_labor_minute < 0 {
            return Err("经济初始金额不能为负".into());
        }
        if !self.price_multiplier.is_finite() || self.price_multiplier < 0.0 {
            return Err("价格倍率无效".into());
        }
        if !self.tax_percent.is_finite() || !(0.0..=100.0).contains(&self.tax_percent) {
            return Err("税率无效".into());
        }
        self.bank.validate()
    }

    pub fn price(&self, base: i64) -> i64 {
        (base as f64 * self.price_multiplier).round().max(0.0) as i64
    }

    pub fn tax(&self, amount: i64) -> i64 {
        (amount as f64 * self.tax_percent / 100.0).round() as i64
    }
}
