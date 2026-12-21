//! AP087: bounded marginal response to a current, witnessed field contact.
//! A quote is not a delivery, and projected output is not actual damage.
#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub struct Gap {
    health_milli:u64,
    missing_milli:u64,
}
impl Gap {
    /// Three reference fire periods are a comparison horizon, not a
    /// prediction of combat duration or a promise of a kill.
    pub fn observed(health_milli:u64,local_output90:u64)->Option<Self>{
        let missing_milli=health_milli.saturating_sub(local_output90.saturating_mul(3));
        (health_milli>0&&missing_milli>0).then_some(Self{health_milli,missing_milli})
    }
    pub fn missing(self)->u64{self.missing_milli}
    pub fn bonus(self,product_output90:u64)->u64{
        ((u128::from(product_output90).saturating_mul(3).min(u128::from(self.missing_milli))
            *1200)/u128::from(self.health_milli)) as u64
    }
}
/// Preserve a distinct range for exact field compatibility below the
/// existing portfolio's 4000 utility ceiling.
pub fn quality(broad:u64,bonus:u64)->u64{
    if bonus==0{broad.min(2800)}else{broad.min(2800).saturating_add(bonus.min(1200))}
}
/// At most two far-field pressure hints, only when there is no free
/// ordinary stock. This is not an independent purchase authorization.
pub fn extra_pressure(existing:u32,gaps:u32)->u32{
    if existing==0{gaps.min(2)}else{0}
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn adequate_local_output_has_no_gap(){
        assert!(Gap::observed(300_000,100_000).is_none());
        assert!(Gap::observed(0,0).is_none());
    }
    #[test]fn reward_actual_compatibility_and_only_missing_output(){
        let gap=Gap::observed(300_000,50_000).unwrap();
        assert_eq!(gap.missing(),150_000);
        assert_eq!(gap.bonus(0),0);
        assert_eq!(gap.bonus(10_000),120);
        assert_eq!(gap.bonus(500_000),600);
    }
    #[test]fn no_score_saturation_or_extra_purchase_when_free_stock_exists(){
        assert_eq!(quality(4000,0),2800);
        assert_eq!(quality(4000,1200),4000);
        assert_eq!(extra_pressure(0,99),2);
        assert_eq!(extra_pressure(1,99),0);
    }
    #[test]fn extreme_values_remain_bounded(){
        assert!(Gap::observed(u64::MAX,0).unwrap().bonus(u64::MAX)<=1200);
        assert!(Gap::observed(10,u64::MAX).is_none());
    }
}
