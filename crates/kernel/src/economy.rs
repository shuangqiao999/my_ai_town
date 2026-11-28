//! 钱包与基础经济：余额用整数，交易要么全成要么不改世界。
use crate::error::{KernelError, Result};
use crate::props::Action;
use crate::World;

#[derive(Debug, Clone, Default)]
pub struct Economy {
    pub(crate) treasury: i64,
}

impl World {
    pub fn set_economy_rules(&mut self, rules: protocol::EconomyRules) {
        self.economy.treasury = rules.treasury;
        self.economy_rules = rules;
    }

    pub fn economy_rules(&self) -> &protocol::EconomyRules {
        &self.economy_rules
    }

    pub fn wallet(&self, actor: &str) -> Option<i64> {
        self.actors.get(actor).map(|a| a.wallet)
    }

    pub fn set_wallet(&mut self, actor: &str, balance: i64) {
        if let Some(a) = self.actors.get_mut(actor) {
            a.wallet = balance.max(0);
        }
    }

    pub fn wallet_view(&self, actor: &str) -> Option<protocol::WalletView> {
        if !self.features.economy {
            return None;
        }
        let a = self.actors.get(actor)?;
        Some(protocol::WalletView {
            currency: self.economy_rules.currency.clone(),
            balance: a.wallet,
            debt: 0,
            credit_limit: 0,
        })
    }

    pub fn treasury(&self) -> i64 {
        self.economy.treasury
    }

    pub fn transfer_money(&mut self, from: &str, to: &str, amount: i64) -> Result<()> {
        ensure!(self.features.economy, KernelError::props("经济开关未开启"));
        ensure!(amount > 0, KernelError::props("金额必须大于 0"));
        ensure!(from != to, KernelError::props("不能转给自己"));
        ensure!(
            self.actors.contains_key(from) && self.actors.contains_key(to),
            KernelError::props("转账双方必须存在")
        );
        let balance = self.actors[from].wallet;
        ensure!(balance >= amount, KernelError::props("余额不足"));
        let next = balance
            .checked_sub(amount)
            .ok_or_else(|| KernelError::props("金额溢出"))?;
        let to_next = self.actors[to]
            .wallet
            .checked_add(amount)
            .ok_or_else(|| KernelError::props("金额溢出"))?;
        self.actor_mut(from).wallet = next;
        self.actor_mut(to).wallet = to_next;
        Ok(())
    }

    pub(crate) fn check_action_money(&self, actor: &str, action: &Action) -> Result<()> {
        if !self.features.economy {
            return Ok(());
        }
        if let Some(price) = action.price {
            let price = self.economy_rules.price(price);
            ensure!(price >= 0, KernelError::props("价格无效"));
            ensure!(
                self.actors.get(actor).is_some_and(|a| a.wallet >= price),
                KernelError::props("余额不足，买不起")
            );
        }
        Ok(())
    }

    pub(crate) fn settle_action_money(
        &mut self,
        actor: &str,
        prop: &str,
        action: &Action,
    ) -> Result<Vec<String>> {
        if !self.features.economy {
            return Ok(vec![]);
        }
        let mut changes = Vec::new();
        let owner = self.props.owner(prop).map(str::to_owned);
        if let Some(base) = action.price {
            let price = self.economy_rules.price(base);
            ensure!(
                self.actors[actor].wallet >= price,
                KernelError::props("余额不足，买不起")
            );
            self.actor_mut(actor).wallet -= price;
            let tax = self.economy_rules.tax(price).min(price);
            let received = price - tax;
            if let Some(owner) = owner.as_deref().filter(|o| *o != actor) {
                self.actor_mut(owner).wallet += received;
            } else {
                self.economy.treasury = self.economy.treasury.saturating_add(received);
            }
            self.economy.treasury = self.economy.treasury.saturating_add(tax);
            changes.push(format!(
                "支付 {price} {}（税 {tax}）",
                self.economy_rules.currency
            ));
        }
        if let Some(base) = action.wage {
            let wage = self.economy_rules.price(base);
            let payer = owner.as_deref().unwrap_or("");
            if payer.is_empty() || payer == actor {
                if self.economy.treasury >= wage {
                    self.economy.treasury -= wage;
                    self.actor_mut(actor).wallet += wage;
                    changes.push(format!("收到工资 {wage} {}", self.economy_rules.currency));
                } else {
                    changes.push("镇公所预算不足，这次没有工资".into());
                }
            } else if self.actors[payer].wallet >= wage {
                self.actor_mut(payer).wallet -= wage;
                self.actor_mut(actor).wallet += wage;
                changes.push(format!("收到工资 {wage} {}", self.economy_rules.currency));
            } else {
                changes.push("雇主余额不足，这次没有工资".into());
            }
        }
        if let Some(base) = action.sell_price {
            let income = self.economy_rules.price(base);
            let from_treasury = self.economy.treasury >= income;
            if from_treasury {
                self.economy.treasury -= income;
                self.actor_mut(actor).wallet += income;
                changes.push(format!("卖出收款 {income} {}", self.economy_rules.currency));
            } else {
                changes.push("镇公所预算不足，这次没有收款".into());
            }
        }
        Ok(changes)
    }
}
