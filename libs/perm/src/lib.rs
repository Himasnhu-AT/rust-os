//! Credentials and POSIX file-permission checks (OSTEP ch. 39: owner/group/other, rwx).
//!
//! Pure logic, no allocation. The rules:
//! - exactly one class applies: the owner class if uid matches, else the group class if the file's
//!   gid is the caller's primary or a supplementary group, else other. A matching class is final:
//!   an owner denied by the owner bits is not rescued by group or other bits;
//! - root (uid 0) may read and write anything; it may execute a directory (search) always and a
//!   file only if some execute bit is set;
//! - there is no setuid/setgid/sticky handling: only the low nine mode bits exist.
#![no_std]
#![forbid(unsafe_code)]

/// Supplementary groups a credential can carry (fixed so the type is Copy and allocation-free).
pub const MAX_GROUPS: usize = 16;
/// The permission bits that exist (rwxrwxrwx).
pub const MODE_MASK: u16 = 0o777;

/// A set of requested access bits.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Access(u8);

impl Access {
    pub const NONE: Access = Access(0);
    pub const X: Access = Access(1);
    pub const W: Access = Access(2);
    pub const R: Access = Access(4);
    pub const RW: Access = Access(6);
    pub const WX: Access = Access(3);
    pub const RX: Access = Access(5);

    pub const fn union(self, o: Access) -> Access {
        Access(self.0 | o.0)
    }
    pub const fn bits(self) -> u8 {
        self.0
    }
    pub const fn contains(self, o: Access) -> bool {
        self.0 & o.0 == o.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CredError {
    TooManyGroups,
}

/// Who is asking: user id, primary group and supplementary groups.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Cred {
    uid: u32,
    gid: u32,
    groups: [u32; MAX_GROUPS],
    ngroups: u8,
}

impl Cred {
    pub const ROOT: Cred = Cred {
        uid: 0,
        gid: 0,
        groups: [0; MAX_GROUPS],
        ngroups: 0,
    };

    /// Supplementary groups beyond MAX_GROUPS are an error, not silently dropped (dropping a group
    /// can only remove access, but a silently different identity is a bug to surface).
    pub fn new(uid: u32, gid: u32, supplementary: &[u32]) -> Result<Cred, CredError> {
        if supplementary.len() > MAX_GROUPS {
            return Err(CredError::TooManyGroups);
        }
        let mut groups = [0; MAX_GROUPS];
        groups[..supplementary.len()].copy_from_slice(supplementary);
        Ok(Cred {
            uid,
            gid,
            groups,
            ngroups: supplementary.len() as u8,
        })
    }

    pub const fn uid(&self) -> u32 {
        self.uid
    }
    pub const fn gid(&self) -> u32 {
        self.gid
    }
    pub fn supplementary(&self) -> &[u32] {
        &self.groups[..self.ngroups as usize]
    }
    pub const fn is_root(&self) -> bool {
        self.uid == 0
    }
    /// Primary or supplementary membership.
    pub fn in_group(&self, gid: u32) -> bool {
        self.gid == gid || self.supplementary().contains(&gid)
    }
}

/// The attributes of a file that permission checks look at.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Meta {
    pub uid: u32,
    pub gid: u32,
    pub mode: u16,
    pub is_dir: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Denied;

/// Checks that cred may do want to a file with these attributes.
pub fn check(cred: &Cred, meta: &Meta, want: Access) -> Result<(), Denied> {
    if want == Access::NONE {
        return Ok(());
    }
    if cred.is_root() {
        if want.contains(Access::X) && !meta.is_dir && meta.mode & 0o111 == 0 {
            return Err(Denied);
        }
        return Ok(());
    }
    let shift = if cred.uid == meta.uid {
        6
    } else if cred.in_group(meta.gid) {
        3
    } else {
        0
    };
    let have = ((meta.mode >> shift) & 7) as u8;
    if have & want.0 == want.0 {
        Ok(())
    } else {
        Err(Denied)
    }
}

/// chmod rule: only the owner or root, and only the nine permission bits.
pub fn may_chmod(cred: &Cred, meta: &Meta, new_mode: u16) -> Result<(), Denied> {
    if new_mode & !MODE_MASK != 0 {
        return Err(Denied);
    }
    if cred.is_root() || cred.uid == meta.uid {
        Ok(())
    } else {
        Err(Denied)
    }
}

/// chown rule: only root may change the owner; the owner may change the group to one they are in
/// (and leaving the uid as is); anyone else may change nothing. A no-op change by the owner is fine.
pub fn may_chown(cred: &Cred, meta: &Meta, new_uid: u32, new_gid: u32) -> Result<(), Denied> {
    if cred.is_root() {
        return Ok(());
    }
    if cred.uid != meta.uid || new_uid != meta.uid {
        return Err(Denied);
    }
    if new_gid == meta.gid || cred.in_group(new_gid) {
        Ok(())
    } else {
        Err(Denied)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(uid: u32, gid: u32, mode: u16) -> Meta {
        Meta {
            uid,
            gid,
            mode,
            is_dir: false,
        }
    }
    fn d(uid: u32, gid: u32, mode: u16) -> Meta {
        Meta {
            uid,
            gid,
            mode,
            is_dir: true,
        }
    }
    fn user(uid: u32, gid: u32, sup: &[u32]) -> Cred {
        Cred::new(uid, gid, sup).unwrap()
    }

    #[test]
    fn owner_group_other_classes() {
        let m = f(1000, 100, 0o640);
        assert!(check(&user(1000, 5, &[]), &m, Access::RW).is_ok());
        assert_eq!(check(&user(1000, 5, &[]), &m, Access::X), Err(Denied));
        assert!(check(&user(2000, 100, &[]), &m, Access::R).is_ok());
        assert_eq!(check(&user(2000, 100, &[]), &m, Access::W), Err(Denied));
        assert_eq!(check(&user(2000, 5, &[]), &m, Access::R), Err(Denied));
    }

    #[test]
    fn owner_class_is_final_even_if_group_and_other_allow() {
        // classic OSTEP/POSIX corner: mode 0o077 locks the owner out although everyone else can read
        let m = f(1000, 100, 0o077);
        assert_eq!(check(&user(1000, 100, &[]), &m, Access::R), Err(Denied));
        assert_eq!(check(&user(1000, 5, &[100]), &m, Access::R), Err(Denied));
        assert!(check(&user(2000, 100, &[]), &m, Access::RW).is_ok());
    }

    #[test]
    fn group_class_is_final_even_if_other_allows() {
        let m = f(1, 100, 0o407);
        assert_eq!(check(&user(2, 100, &[]), &m, Access::R), Err(Denied));
        assert!(check(&user(2, 5, &[]), &m, Access::RW).is_ok());
    }

    #[test]
    fn supplementary_groups_count() {
        let m = f(1, 100, 0o060);
        assert!(check(&user(2, 5, &[7, 100]), &m, Access::RW).is_ok());
        assert_eq!(check(&user(2, 5, &[7, 101]), &m, Access::R), Err(Denied));
    }

    #[test]
    fn every_bit_combination_matches_the_mode_exactly() {
        for mode in 0..=0o777u16 {
            for (cred, shift) in [
                (user(1, 10, &[]), 6),
                (user(2, 10, &[]), 3),
                (user(3, 11, &[]), 0),
            ] {
                let m = f(1, 10, mode);
                for want in 0..8u8 {
                    let a = Access::NONE
                        .union(if want & 4 != 0 {
                            Access::R
                        } else {
                            Access::NONE
                        })
                        .union(if want & 2 != 0 {
                            Access::W
                        } else {
                            Access::NONE
                        })
                        .union(if want & 1 != 0 {
                            Access::X
                        } else {
                            Access::NONE
                        });
                    let have = ((mode >> shift) & 7) as u8;
                    assert_eq!(
                        check(&cred, &m, a).is_ok(),
                        have & want == want,
                        "mode {mode:o} want {want} shift {shift}"
                    );
                }
            }
        }
    }

    #[test]
    fn root_bypasses_rw_but_not_missing_execute_on_files() {
        let m = f(1000, 100, 0o000);
        assert!(check(&Cred::ROOT, &m, Access::RW).is_ok());
        assert_eq!(check(&Cred::ROOT, &m, Access::X), Err(Denied));
        assert_eq!(check(&Cred::ROOT, &m, Access::RX), Err(Denied));
        assert!(check(&Cred::ROOT, &f(1, 1, 0o001), Access::X).is_ok());
        assert!(check(&Cred::ROOT, &f(1, 1, 0o010), Access::X).is_ok());
        assert!(check(&Cred::ROOT, &d(1, 1, 0o000), Access::RW.union(Access::X)).is_ok());
    }

    #[test]
    fn root_is_uid_zero_not_gid_zero() {
        let m = f(1000, 0, 0o000);
        assert_eq!(check(&user(5, 0, &[0]), &m, Access::R), Err(Denied));
        assert!(check(&user(0, 5, &[]), &m, Access::R).is_ok());
    }

    #[test]
    fn empty_request_always_ok() {
        assert!(check(&user(9, 9, &[]), &f(1, 1, 0), Access::NONE).is_ok());
    }

    #[test]
    fn too_many_groups_is_an_error() {
        assert_eq!(
            Cred::new(1, 1, &[0; MAX_GROUPS + 1]),
            Err(CredError::TooManyGroups)
        );
        assert!(Cred::new(1, 1, &[0; MAX_GROUPS]).is_ok());
    }

    #[test]
    fn chmod_rules() {
        let m = f(1000, 100, 0o600);
        assert!(may_chmod(&user(1000, 1, &[]), &m, 0o644).is_ok());
        assert!(may_chmod(&Cred::ROOT, &m, 0o000).is_ok());
        assert_eq!(may_chmod(&user(2000, 100, &[]), &m, 0o644), Err(Denied));
        // setuid/sticky bits are not supported: rejected, not masked off
        assert_eq!(may_chmod(&Cred::ROOT, &m, 0o4755), Err(Denied));
    }

    #[test]
    fn chown_rules() {
        let m = f(1000, 100, 0o600);
        assert!(may_chown(&Cred::ROOT, &m, 5, 6).is_ok());
        // owner cannot give the file away
        assert_eq!(may_chown(&user(1000, 100, &[]), &m, 5, 100), Err(Denied));
        // owner can move it to a group they are in, but not to one they are not in
        assert!(may_chown(&user(1000, 100, &[7]), &m, 1000, 7).is_ok());
        assert_eq!(may_chown(&user(1000, 100, &[7]), &m, 1000, 8), Err(Denied));
        assert!(may_chown(&user(1000, 100, &[]), &m, 1000, 100).is_ok());
        assert_eq!(may_chown(&user(2000, 100, &[]), &m, 2000, 100), Err(Denied));
    }
}
