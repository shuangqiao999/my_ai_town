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
            debt: a.bank.debt,
            credit_limit: self.credit_limit(&a.bank),
        })
    }

    pub fn bank_view(&self, actor: &str) -> Option<protocol::BankAccountView> {
        if !self.features.finance {
            return None;
        }
        let bank = &self.actors.get(actor)?.bank;
        Some(protocol::BankAccountView {
            deposits: bank.deposits,
            debt: bank.debt,
            credit_limit: self.credit_limit(bank),
            credit_score: bank.credit_score,
        })
    }

    fn credit_limit(&self, bank: &crate::actor::BankAccount) -> i64 {
        if bank.credit_limit > 0 {
            bank.credit_limit
        } else {
            self.economy_rules.bank.credit_limit
        }
    }

    pub fn has_bank(&self, actor: &str) -> bool {
        if !self.features.finance {
            return false;
        }
        let Some(a) = self.actors.get(actor) else {
            return false;
        };
        self.topo.props().iter().any(|p| {
            p.locale == a.locus.locale
                && !p.withdrawn
                && self.sees_prop(actor, &p.id)
                && p.verbs
                    .iter()
                    .filter_map(|v| v.action.as_ref())
                    .any(|a| a.bank)
        })
    }

    pub fn bank_deposit(&mut self, actor: &str, amount: i64) -> Result<()> {
        ensure!(self.features.finance, KernelError::props("金融开关未开启"));
        ensure!(amount > 0, KernelError::props("金额必须大于 0"));
        ensure!(
            self.actors[actor].wallet >= amount,
            KernelError::props("现金不足")
        );
        self.actor_mut(actor).wallet -= amount;
        self.actor_mut(actor).bank.deposits += amount;
        Ok(())
    }

    pub fn bank_withdraw(&mut self, actor: &str, amount: i64) -> Result<()> {
        ensure!(self.features.finance, KernelError::props("金融开关未开启"));
        ensure!(amount > 0, KernelError::props("金额必须大于 0"));
        ensure!(
            self.actors[actor].bank.deposits >= amount,
            KernelError::props("存款不足")
        );
        self.actor_mut(actor).bank.deposits -= amount;
        self.actor_mut(actor).wallet += amount;
        Ok(())
    }

    pub fn bank_borrow(&mut self, actor: &str, amount: i64) -> Result<()> {
        ensure!(self.features.finance, KernelError::props("金融开关未开启"));
        ensure!(amount > 0, KernelError::props("金额必须大于 0"));
        let account = &self.actors[actor].bank;
        let limit = self.credit_limit(account);
        let room = (limit - account.debt).max(0);
        ensure!(amount <= room, KernelError::props("超过信用额度"));
        ensure!(
            self.economy.treasury >= amount,
            KernelError::props("银行准备金不足")
        );
        self.economy.treasury -= amount;
        let account = self.actor_mut(actor);
        account.wallet += amount;
        account.bank.debt += amount;
        account.bank.credit_limit = limit;
        account.bank.credit_score = (account.bank.credit_score - 1).max(0);
        self.create_loan(actor, amount);
        Ok(())
    }

    pub fn bank_repay(&mut self, actor: &str, amount: i64) -> Result<()> {
        ensure!(self.features.finance, KernelError::props("金融开关未开启"));
        ensure!(amount > 0, KernelError::props("金额必须大于 0"));
        ensure!(
            self.actors[actor].wallet >= amount && self.actors[actor].bank.debt >= amount,
            KernelError::props("现金或欠款不足")
        );
        self.actor_mut(actor).wallet -= amount;
        let account = self.actor_mut(actor);
        account.bank.debt -= amount;
        if account.bank.debt == 0 {
            account.bank.credit_score = (account.bank.credit_score + 2).min(100);
        }
        self.economy.treasury += amount;
        self.repay_loans(actor, amount);
        Ok(())
    }

    pub(crate) fn settle_bank_day(&mut self) {
        if !self.features.finance {
            return;
        }
        let day = crate::calendar::day_index(self.minutes);
        for actor in self.actors.values_mut() {
            if actor.bank.last_interest_day >= day {
                continue;
            }
            actor.bank.last_interest_day = day;
            let deposit_interest = (actor.bank.deposits as f64
                * self.economy_rules.bank.deposit_daily_percent
                / 100.0)
                .round() as i64;
            if deposit_interest > 0 && self.economy.treasury >= deposit_interest {
                self.economy.treasury -= deposit_interest;
                actor.bank.deposits += deposit_interest;
            }
            let loan_interest =
                (actor.bank.debt as f64 * self.economy_rules.bank.loan_daily_percent / 100.0)
                    .round() as i64;
            actor.bank.debt += loan_interest;
            if actor.bank.debt > 0 {
                actor.bank.credit_score = (actor.bank.credit_score - 1).max(0);
            }
        }
        self.default_overdue_loans();
    }

    /// 天亮结算雇佣工资：到期的合同结束并通知双方；生效中的由雇主按日付薪，
    /// 雇主拿不出钱时雇员知道但钱不扣。先收集再结算，避免边迭代边改。
    pub(crate) fn settle_employment_wages(&mut self) {
        if !self.features.economy {
            return;
        }
        let day = crate::calendar::day_index(self.minutes);
        let mut expired: Vec<(String, String, String)> = Vec::new();
        let mut wages: Vec<(String, String, i64)> = Vec::new();
        for contract in self.employments.values() {
            if contract.status != crate::contract::ContractStatus::Active {
                continue;
            }
            if day >= contract.until_day {
                expired.push((
                    contract.id.clone(),
                    contract.employer.clone(),
                    contract.employee.clone(),
                ));
            } else {
                wages.push((
                    contract.employer.clone(),
                    contract.employee.clone(),
                    contract.wage,
                ));
            }
        }
        let name = |world: &Self, id: &str| {
            world
                .actors
                .get(id)
                .map_or_else(|| id.to_string(), |a| a.name.clone())
        };
        for (id, employer, employee) in expired {
            if let Some(contract) = self.employments.get_mut(&id) {
                contract.status = crate::contract::ContractStatus::Ended;
            }
            let (employer_name, employee_name) = (name(self, &employer), name(self, &employee));
            self.notify(
                &employer,
                format!("与{employee_name}的雇佣合同到期结束了。"),
            );
            self.notify(
                &employee,
                format!("与{employer_name}的雇佣合同到期结束了。"),
            );
        }
        let currency = self.economy_rules.currency.clone();
        for (employer, employee, wage) in wages {
            let employer_has = self
                .actors
                .get(&employer)
                .is_some_and(|a| a.wallet >= wage);
            if employer_has {
                if let Some(from) = self.actors.get_mut(&employer) {
                    from.wallet -= wage;
                }
                if let Some(to) = self.actors.get_mut(&employee) {
                    to.wallet += wage;
                }
                let employer_name = name(self, &employer);
                self.notify(&employee, format!("收到{employer_name}发的工资 {wage} {currency}。"));
                self.notify(&employer, format!("支付了雇员工资 {wage} {currency}。"));
            } else {
                self.notify(
                    &employee,
                    format!("雇主今天拿不出 {wage} {currency} 的工资。"),
                );
            }
        }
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
