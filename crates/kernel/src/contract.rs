//! 贷款契约：一笔借款对应一张契约，逾期降低信用；余额仍以银行账户为准。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EmploymentContract {
    pub id: String,
    pub employer: String,
    pub employee: String,
    pub wage: i64,
    pub until_day: i64,
    pub status: ContractStatus,
}

impl crate::World {
    pub fn employment_contracts(&self, actor: &str) -> Vec<protocol::EmploymentContractView> {
        if !self.features.economy {
            return vec![];
        }
        self.employments
            .values()
            .filter(|c| c.employer == actor || c.employee == actor)
            .map(|c| protocol::EmploymentContractView {
                id: c.id.clone(),
                employer: c.employer.clone(),
                employee: c.employee.clone(),
                wage: c.wage,
                until_day: c.until_day,
                status: match c.status {
                    ContractStatus::Active => protocol::EmploymentStatus::Active,
                    _ => protocol::EmploymentStatus::Ended,
                },
            })
            .collect()
    }

    pub fn offer_employment(
        &mut self,
        employer: &str,
        employee: &str,
        wage: i64,
        days: i64,
    ) -> Result<(), crate::error::KernelError> {
        ensure!(
            self.features.economy,
            crate::error::KernelError::props("经济开关未开启")
        );
        ensure!(
            employer != employee,
            crate::error::KernelError::props("不能雇自己")
        );
        ensure!(wage > 0, crate::error::KernelError::props("工资必须大于 0"));
        ensure!(
            (1..=3650).contains(&days),
            crate::error::KernelError::props("合同天数无效")
        );
        let a = self
            .actors
            .get(employer)
            .ok_or_else(|| crate::error::KernelError::props("雇主不存在"))?;
        let b = self
            .actors
            .get(employee)
            .ok_or_else(|| crate::error::KernelError::props("雇员不存在"))?;
        ensure!(
            a.locus.locale == b.locus.locale,
            crate::error::KernelError::props("雇佣双方须在同一地点")
        );
        ensure!(
            !self.employments.values().any(|c| c.employer == employer
                && c.employee == employee
                && c.status == ContractStatus::Active),
            crate::error::KernelError::props("已有生效中的雇佣合同")
        );
        let id = format!("job:{}:{}", employer, self.employments.len() + 1);
        self.employments.insert(
            id.clone(),
            EmploymentContract {
                id,
                employer: employer.into(),
                employee: employee.into(),
                wage,
                until_day: crate::calendar::day_index(self.minutes) + days,
                status: ContractStatus::Active,
            },
        );
        Ok(())
    }

    pub fn end_employment(
        &mut self,
        employer: &str,
        employee: &str,
    ) -> Result<(), crate::error::KernelError> {
        let c = self
            .employments
            .values_mut()
            .find(|c| {
                c.employer == employer
                    && c.employee == employee
                    && c.status == ContractStatus::Active
            })
            .ok_or_else(|| crate::error::KernelError::props("没有生效中的雇佣合同"))?;
        c.status = ContractStatus::Ended;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContractStatus {
    Active,
    Repaid,
    Defaulted,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LoanContract {
    pub id: String,
    pub borrower: String,
    pub principal: i64,
    pub outstanding: i64,
    pub due_day: i64,
    pub status: ContractStatus,
}

impl crate::World {
    pub fn loan_contracts(&self, actor: &str) -> Vec<protocol::LoanContractView> {
        if !self.features.finance {
            return vec![];
        }
        let mut loans: Vec<_> = self
            .contracts
            .values()
            .filter(|c| c.borrower == actor)
            .map(|c| protocol::LoanContractView {
                id: c.id.clone(),
                principal: c.principal,
                outstanding: c.outstanding,
                due_day: c.due_day,
                status: match c.status {
                    ContractStatus::Active => protocol::LoanContractStatus::Active,
                    ContractStatus::Repaid => protocol::LoanContractStatus::Repaid,
                    ContractStatus::Defaulted => protocol::LoanContractStatus::Defaulted,
                    ContractStatus::Ended => protocol::LoanContractStatus::Defaulted,
                },
            })
            .collect();
        loans.sort_by_key(|c| c.due_day);
        loans
    }

    pub(crate) fn create_loan(&mut self, actor: &str, amount: i64) {
        let id = format!("loan:{}:{}", actor, self.contracts.len() + 1);
        self.contracts.insert(
            id.clone(),
            LoanContract {
                id,
                borrower: actor.into(),
                principal: amount,
                outstanding: amount,
                due_day: crate::calendar::day_index(self.minutes) + 30,
                status: ContractStatus::Active,
            },
        );
    }

    pub(crate) fn repay_loans(&mut self, actor: &str, mut amount: i64) {
        let mut active: Vec<_> = self
            .contracts
            .values_mut()
            .filter(|c| c.borrower == actor && c.status == ContractStatus::Active)
            .collect();
        active.sort_by_key(|c| c.due_day);
        for contract in active {
            if amount <= 0 {
                break;
            }
            let paid = amount.min(contract.outstanding);
            contract.outstanding -= paid;
            amount -= paid;
            if contract.outstanding == 0 {
                contract.status = ContractStatus::Repaid;
            }
        }
    }

    pub(crate) fn default_overdue_loans(&mut self) {
        if !self.features.finance {
            return;
        }
        let day = crate::calendar::day_index(self.minutes);
        let mut defaulted = Vec::new();
        for contract in self.contracts.values_mut() {
            if contract.status == ContractStatus::Active
                && contract.outstanding > 0
                && day > contract.due_day
            {
                contract.status = ContractStatus::Defaulted;
                defaulted.push(contract.borrower.clone());
            }
        }
        for actor in defaulted {
            if let Some(a) = self.actors.get_mut(&actor) {
                a.bank.credit_score = (a.bank.credit_score - 10).max(0);
            }
        }
    }
}
