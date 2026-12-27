//! Persistent physical columns behind the existing global native slot ABI.
//!
//! Global slots remain stable-ID ordered and are coordinator lookup handles,
//! never physical region-local offsets. Each value exists exactly once:
//! either in the ordinary dense Vec or in one region's actual Vec.
//! All columns use the same placement and compaction mask. Region membership
//! is sticky until a later explicit full-continuation migration protocol.

use std::collections::BTreeMap;
use std::ops::{Index, IndexMut};
use vera20k_sim_storage::sim::slots::Placement;

pub type RegionKey = (u16,u16);

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct StorageConfig {
    pub tile_side:u16,
    pub parallel:bool,
}

impl StorageConfig {
    pub fn region(self,x:u16,y:u16)->RegionKey {
        (x/self.tile_side,y/self.tile_side)
    }
}

#[derive(Debug,Clone,Copy)]
struct Address {
    region:RegionKey,
    local:usize,
}

#[derive(Debug,Clone)]
pub(super) struct Bucket<T> {
    pub slots:Vec<usize>,
    pub values:Vec<T>,
}

impl<T> Default for Bucket<T> {
    fn default()->Self {Self{slots:Vec::new(),values:Vec::new()}}
}

#[derive(Debug,Clone)]
pub(super) struct Regional<T> {
    addresses:Vec<Address>,
    buckets:BTreeMap<RegionKey,Bucket<T>>,
}

#[derive(Debug,Clone)]
pub(super) enum Column<T> {
    Dense(Vec<T>),
    Regional(Regional<T>),
}

impl<T> Default for Column<T> {
    fn default()->Self {Self::Dense(Vec::new())}
}

impl<T> Column<T> {
    pub fn len(&self)->usize {
        match self {Self::Dense(v)=>v.len(),Self::Regional(r)=>r.addresses.len()}
    }

    pub fn reserve(&mut self,n:usize) {
        match self {Self::Dense(v)=>v.reserve(n),Self::Regional(r)=>r.addresses.reserve(n)}
    }

    pub fn region(&self,slot:usize)->Option<RegionKey> {
        match self {Self::Dense(_)=>None,Self::Regional(r)=>r.addresses.get(slot).map(|a|a.region)}
    }

    pub fn dense_mut(&mut self)->Option<&mut [T]> {
        match self {Self::Dense(v)=>Some(v.as_mut_slice()),_=>None}
    }

    pub fn buckets_mut(&mut self)->Option<&mut BTreeMap<RegionKey,Bucket<T>>> {
        match self {Self::Regional(r)=>Some(&mut r.buckets),_=>None}
    }

    pub fn get(&self,slot:usize)->Option<&T> {
        match self {
            Self::Dense(v)=>v.get(slot),
            Self::Regional(r)=>{
                let a=r.addresses.get(slot)?;
                r.buckets.get(&a.region)?.values.get(a.local)
            }
        }
    }

    pub fn iter(&self)->impl DoubleEndedIterator<Item=&T>+ExactSizeIterator {
        (0..self.len()).map(move |i|&self[i])
    }

    /// Rare global mutable sweeps (name retirement, selection, save fixtures)
    /// preserve the native ID order. Only references, never records, are
    /// gathered. Ordinary mode retains the original direct slice iterator.
    pub fn iter_mut(&mut self)->impl DoubleEndedIterator<Item=&mut T> {
        let (dense,regional):(&mut [T],Vec<&mut T>)=match self {
            Self::Dense(v)=>(v.as_mut_slice(),Vec::new()),
            Self::Regional(r)=>{
                let mut refs:Vec<Option<&mut T>>=(0..r.addresses.len()).map(|_|None).collect();
                for bucket in r.buckets.values_mut() {
                    for (&slot,value) in bucket.slots.iter().zip(&mut bucket.values) {
                        assert!(refs[slot].replace(value).is_none());
                    }
                }
                (&mut [],refs.into_iter().map(|v|v.expect("complete regional column")).collect())
            }
        };
        dense.iter_mut().chain(regional)
    }

    /// Consume the dense column exactly once. No cloned GameEntity, shadow
    /// hot row or frame-by-frame split/rejoin. Existing global slots remain
    /// valid because logical index order is unchanged.
    pub fn regionalize(&mut self,keys:&[RegionKey]) {
        let Self::Dense(old)=self else {panic!("column already regional")};
        assert_eq!(old.len(),keys.len());
        let mut r=Regional{addresses:Vec::with_capacity(keys.len()),buckets:BTreeMap::new()};
        for (slot,(value,&region)) in std::mem::take(old).into_iter().zip(keys).enumerate() {
            let address=r.push(region,slot,value);
            r.addresses.push(address);
        }
        *self=Self::Regional(r);
    }

    /// Same native Placement operation, but move the real replacement row
    /// to its newly admitted physical region if necessary.
    pub fn write(&mut self,edit:Placement,key:RegionKey,value:T) {
        match self {
            Self::Dense(v)=>edit.write(v,value),
            Self::Regional(r)=>{
                let slot=edit.index();
                if edit.reuses_row() {
                    let old=r.addresses[slot];
                    if old.region==key {
                        r.buckets.get_mut(&key).unwrap().values[old.local]=value;
                    } else {
                        r.remove_physical(old);
                        let address=r.push(key,slot,value);
                        r.addresses[slot]=address;
                    }
                } else {
                    // Out-of-order insert changes only coordinator indices.
                    // Ordinary monotonic ID append takes the fast path.
                    if slot<r.addresses.len() {
                        for bucket in r.buckets.values_mut() {
                            for s in &mut bucket.slots {if *s>=slot {*s+=1;}}
                        }
                    }
                    let address=r.push(key,slot,value);
                    r.addresses.insert(slot,address);
                }
            }
        }
    }

    /// Relocate the existing value, not a replacement row. Preserve the
    /// canonical slot and repair the source swap-remove address.
    pub fn relocate(&mut self,slot:usize,from:RegionKey,to:RegionKey) {
        let Self::Regional(r)=self else {panic!("relocation requires regional storage")};
        let old=r.addresses[slot];
        assert_eq!(old.region,from);
        if from==to {return;}
        let value=r.take_physical(old);
        let address=r.push(to,slot,value);
        r.addresses[slot]=address;
    }

    /// Remove native tombstones, retaining actual region membership of all
    /// remaining values. Rebuild only the logical address table. No records
    /// are exported to an ordinary global store.
    pub fn retain_mask(&mut self,keep:&[bool]) {
        assert_eq!(self.len(),keep.len());
        match self {
            Self::Dense(v)=>{
                let mut i=0;
                v.retain(|_|{let yes=keep[i];i+=1;yes});
            }
            Self::Regional(r)=>{
                let mut new_index=vec![usize::MAX;keep.len()];
                let mut n=0;
                for (i,&yes) in keep.iter().enumerate() {
                    if yes {new_index[i]=n;n+=1;}
                }
                let mut addresses=vec![Address{region:(0,0),local:usize::MAX};n];
                r.buckets.retain(|&region,bucket|{
                    let mut cursor=0;
                    bucket.values.retain(|_|{
                        let yes=keep[bucket.slots[cursor]];
                        cursor+=1;yes
                    });
                    bucket.slots.retain(|&s|keep[s]);
                    for (local,slot) in bucket.slots.iter_mut().enumerate() {
                        *slot=new_index[*slot];
                        addresses[*slot]=Address{region,local};
                    }
                    !bucket.slots.is_empty()
                });
                assert!(addresses.iter().all(|a|a.local!=usize::MAX));
                r.addresses=addresses;
            }
        }
    }

    pub fn retain_dense(&mut self,keep:impl FnMut(&T)->bool) {
        let Self::Dense(v)=self else {panic!("regional compaction needs exact mask")};
        v.retain(keep);
    }

    /// Only the ordinary native compaction path calls this.
    pub fn truncate_dense(&mut self,n:usize) {
        let Self::Dense(v)=self else {panic!("regional compaction needs exact mask")};
        v.truncate(n);
    }
}

impl<T> Regional<T> {
    fn push(&mut self,region:RegionKey,slot:usize,value:T)->Address {
        let b=self.buckets.entry(region).or_default();
        let local=b.values.len();
        b.slots.push(slot);b.values.push(value);
        Address{region,local}
    }

    fn remove_physical(&mut self,a:Address) {drop(self.take_physical(a));}

    fn take_physical(&mut self,a:Address)->T {
        let b=self.buckets.get_mut(&a.region).expect("region exists");
        b.slots.swap_remove(a.local);
        let value=b.values.swap_remove(a.local);
        if let Some(&moved)=b.slots.get(a.local) {
            self.addresses[moved].local=a.local;
        }
        if b.slots.is_empty() {self.buckets.remove(&a.region);}
        value
    }
}

impl<T> Index<usize> for Column<T> {
    type Output=T;
    #[inline]
    fn index(&self,slot:usize)->&T {self.get(slot).expect("native column index")}
}

impl<T> IndexMut<usize> for Column<T> {
    #[inline]
    fn index_mut(&mut self,slot:usize)->&mut T {
        match self {
            Self::Dense(v)=>&mut v[slot],
            Self::Regional(r)=>{
                let a=r.addresses[slot];
                &mut r.buckets.get_mut(&a.region).expect("region exists").values[a.local]
            }
        }
    }
}

#[cfg(all(test,tests_sim_world))]
mod tests {
    use super::*;
    use vera20k_sim_storage::sim::slots::Slots;

    #[test]
    fn spatial_column_real_storage_lifecycle_keeps_global_order() {
        let mut slots=Slots::default();
        let mut column=Column::default();
        for (id,key) in [(1,(0,0)),(3,(1,0)),(5,(0,0))] {
            column.write(slots.place(id),key,id);
        }
        column.regionalize(&[(0,0),(1,0),(0,0)]);
        column.write(slots.place(2),(2,0),2);
        assert_eq!(column.iter().copied().collect::<Vec<_>>(),vec![1,2,3,5]);
        column.write(slots.place(3),(0,0),33);
        assert_eq!(column.region(2),Some((0,0)));
        for value in column.iter_mut() {*value+=10;}
        slots.remove(2);
        let keep=[true,false,true,true];
        slots.compact(|_,_|{});
        column.retain_mask(&keep);
        assert_eq!(column.iter().copied().collect::<Vec<_>>(),vec![11,43,15]);
        assert_eq!(column.region(0),Some((0,0)));
        assert_eq!(column.region(1),Some((0,0)));
        assert_eq!(column.region(2),Some((0,0)));
        let mut buckets=column.buckets_mut().unwrap().values_mut();
        assert_eq!(buckets.next().unwrap().values.len(),3);
        assert!(buckets.next().is_none());
    }
}
