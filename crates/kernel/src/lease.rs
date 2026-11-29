//! 租约：产权仍是原主的，租客在到期前可使用；到期或结束即收回。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeaseContract {
    pub id: String,
    pub owner: String,
    pub user: String,
    pub prop: String,
    pub fee: i64,
    pub until_day: i64,
    pub status: crate::contract::ContractStatus,
}

impl crate::World {
    pub fn lease_contracts(&self, actor: &str) -> Vec<protocol::LeaseContractView> {
        if !self.features.ownership {
            return vec![];
        }
        self.leases
            .values()
            .filter(|c| c.owner == actor || c.user == actor)
            .map(|c| protocol::LeaseContractView {
                id: c.id.clone(),
                owner: c.owner.clone(),
                user: c.user.clone(),
                prop: c.prop.clone(),
                fee: c.fee,
                until_day: c.until_day,
                status: if c.status == crate::contract::ContractStatus::Active {
                    protocol::EmploymentStatus::Active
                } else {
                    protocol::EmploymentStatus::Ended
                },
            })
            .collect()
    }

    pub fn offer_lease(
        &mut self,
        owner: &str,
        user: &str,
        prop: &str,
        days: i64,
        fee: i64,
    ) -> Result<(), crate::error::KernelError> {
        ensure!(
            self.features.ownership,
            crate::error::KernelError::props("产权开关未开启")
        );
        ensure!(
            owner != user,
            crate::error::KernelError::props("不能租给自己")
        );
        ensure!(
            (1..=3650).contains(&days),
            crate::error::KernelError::props("租期无效")
        );
        ensure!(fee >= 0, crate::error::KernelError::props("租金无效"));
        ensure!(
            self.props.owner(prop) == Some(owner),
            crate::error::KernelError::props("只能出租自己名下的东西")
        );
        let id = format!("lease:{}:{}", owner, self.leases.len() + 1);
        self.leases.insert(
            id.clone(),
            LeaseContract {
                id,
                owner: owner.into(),
                user: user.into(),
                prop: prop.into(),
                fee,
                until_day: crate::calendar::day_index(self.minutes) + days,
                status: crate::contract::ContractStatus::Active,
            },
        );
        Ok(())
    }

    pub fn end_lease(
        &mut self,
        owner: &str,
        user: &str,
        prop: &str,
    ) -> Result<(), crate::error::KernelError> {
        let c = self
            .leases
            .values_mut()
            .find(|c| {
                c.owner == owner
                    && c.user == user
                    && c.prop == prop
                    && c.status == crate::contract::ContractStatus::Active
            })
            .ok_or_else(|| crate::error::KernelError::props("没有生效中的租约"))?;
        c.status = crate::contract::ContractStatus::Ended;
        Ok(())
    }

    pub(crate) fn lease_allows(&self, user: &str, prop: &str) -> bool {
        let day = crate::calendar::day_index(self.minutes);
        self.leases.values().any(|c| {
            c.user == user
                && c.prop == prop
                && c.status == crate::contract::ContractStatus::Active
                && day <= c.until_day
        })
    }
}
