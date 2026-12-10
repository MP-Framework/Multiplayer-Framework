//! Read-only hair colour property diagnostic, current supported title only.
//! Do NOT use these hashes as shader colours or as a property setter.
//! 0x3015702 resolves the appearance component. Its tail call 0x13a7af0
//! reads PRIMARY, then FALLBACK if the primary value is zero, and resolves
//! the chosen value in JOAAT("hair_color"). Nothing here changes the ped.
use super::super::{Guid, read};

const PRIMARY:u32 = 0x7b0e292d;
const FALLBACK:u32 = 0x38a6a44c;
const GROUP:usize = 144;
const MAX_GROUPS:usize = 128;
const MAX_PROBES:usize = 8;

/// Outer Option from hair_keys is acquisition status. An inner None is a
/// confirmed absent property, Some(0) means present with value zero.
#[derive(Clone,Copy,Debug,Eq,PartialEq)]
pub(crate) struct HairKeys {
    pub(crate) primary:Option<u32>,
    pub(crate) fallback:Option<u32>,
}
impl HairKeys {
    pub(crate) fn effective(self)->Option<u32> {
        self.primary.filter(|&h| h!=0).or(self.fallback.filter(|&h| h!=0))
    }
}

/// Same group/fingerprint and full-key test as 0x2253c0, but abort on
/// unreadable, invalid, or excessively long probes. Never blindly call
/// the title's unbounded open-addressing loop on a streaming table.
fn property(groups:usize, key:u32, mut get:impl FnMut(usize)->Option<[u8;GROUP]>)->Option<Option<u32>> {
    if groups==0 {return Some(None);}
    if !groups.is_power_of_two() || groups>MAX_GROUPS {return None;}
    let start=(key>>7) as usize;
    for step in 0..groups.min(MAX_PROBES) {
        let row=get((start+step)&(groups-1))?;
        for slot in 0..16 {
            if row[slot] != (key&0x7f) as u8 {continue;}
            let at=16+slot*8;
            if u32::from_le_bytes(row[at..at+4].try_into().ok()?)==key {
                return Some(Some(u32::from_le_bytes(row[at+4..at+8].try_into().ok()?)));
            }
        }
        // The worker's VPSIGNB(v,v)/movemask is negative only for -128.
        if row[..16].contains(&0x80) {return Some(None);}
    }
    None
}

pub(crate) fn hair_keys(ped:Guid)->Option<HairKeys> {
    super::with_ped(ped,|b,object,_|{
        // Confirm exact query constants/instructions in addition to timestamp,
        // image size, ped lookup and appearance lookup guards in with_ped().
        for (at,sig) in [(0x13a7b88,[0x41,0xb9,0x2d,0x29,0x0e,0x7b]),
                         (0x13a7bfd,[0x41,0xb9,0x4c,0xa4,0xa6,0x38]),
                         (0x13a7ba6,[0xba,0x16,0xee,0xff,0x23,0x48]),
                         (0x2253c0,[0x56,0x41,0xc7,0x00,0x00,0x00])] {
            if read::<[u8;6]>(b.checked_add(at)?)? != sig {return None;}
        }
        let handle=read::<u32>(object.checked_add(0x9c)?)?;
        // SAFETY: same guarded leaf and numeric handle as active_variants;
        // caller holds the native lock for this entire read.
        let component=unsafe{
            let get:extern "system" fn(u32)->usize=std::mem::transmute(b+super::APPEARANCE);
            get(handle)
        };
        if component==0 || read::<u32>(component.checked_add(0x154)?)?==0 {return None;}
        let groups=read::<u32>(component.checked_add(0x2d0)?)? as usize;
        let table=read::<usize>(component.checked_add(0x2d8)?)?;
        if groups!=0 && (table<0x10000 || table&15!=0) {return None;}
        let row=|index:usize| read::<[u8;GROUP]>(table.checked_add(index.checked_mul(GROUP)?)?);
        Some(HairKeys{primary:property(groups,PRIMARY,row)?,fallback:property(groups,FALLBACK,row)?})
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matching_fingerprint_requires_full_key_and_preserves_present_zero() {
        let mut row=[0x80;GROUP];
        for (slot,k,v) in [(0usize,PRIMARY^128,11u32),(1,PRIMARY,0)] {
            row[slot]=(k&127) as u8;
            row[16+slot*8..20+slot*8].copy_from_slice(&k.to_le_bytes());
            row[20+slot*8..24+slot*8].copy_from_slice(&v.to_le_bytes());
        }
        assert_eq!(property(1,PRIMARY,|_|Some(row)),Some(Some(0)));
        assert_eq!(property(1,FALLBACK,|_|Some(row)),Some(None));
        assert_eq!(HairKeys{primary:Some(0),fallback:Some(9)}.effective(),Some(9));
        assert_eq!(HairKeys{primary:Some(7),fallback:Some(9)}.effective(),Some(7));
    }
    #[test]
    fn malformed_tables_are_unknown_and_probes_are_bounded() {
        assert_eq!(property(3,PRIMARY,|_|panic!()),None);
        assert_eq!(property(256,PRIMARY,|_|panic!()),None);
        assert_eq!(property(1,PRIMARY,|_|None),None);
        let mut n=0;
        assert_eq!(property(32,PRIMARY,|_|{n+=1;Some([0;GROUP])}),None);
        assert_eq!(n,MAX_PROBES);
    }
}
