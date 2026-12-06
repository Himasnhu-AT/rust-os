//! The whole chain on the host: shadow file text -> login -> credentials -> file service session.
use authd::argon2::{Params, ZERO_BLOCK};
use authd::auth::{AuthError, Authenticator};
use authd::lockout::Policy;
use authd::phc::PasswordHash;
use authd::userdb::UserDb;
use fsproto::wire::*;
use fsserver::Server;

const P: Params = Params {
    m_kib: 32,
    t: 1,
    p: 1,
};

fn hash(pw: &str, salt: u8) -> String {
    let mut mem = vec![ZERO_BLOCK; P.blocks()];
    PasswordHash::create(P, pw.as_bytes(), &[salt; 16], &mut mem)
        .unwrap()
        .encode()
}

#[test]
fn login_then_file_access_follows_the_users_identity() {
    let passwd = "root:x:0:0::/root:/bin/sh\nalice:x:1000:100::/home/alice:/bin/sh\nauthd:x:50:50::/:/bin/false\n";
    let group = "root:x:0:\nusers:x:100:alice\nauthd:x:50:\n";
    let shadow = format!(
        "root:{}\nalice:{}\nauthd:!\n",
        hash("toor", 1),
        hash("wonderland", 2)
    );
    let db = UserDb::parse(passwd, group, &shadow).unwrap();
    let mut auth = Authenticator::new(db, Policy::DEFAULT, P).unwrap();
    let mut scratch = vec![ZERO_BLOCK; auth.scratch_blocks()];

    let mut fs = Server::new(1 << 20);
    {
        let v = fs.vfs_mut();
        let etc = v.mkdir("/", "/etc", 0o755).unwrap();
        v.set_owner(etc, 0, 0).unwrap();
        let sh = v.create_file("/", "/etc/shadow", 0o600).unwrap();
        v.write_at(sh, 0, shadow.as_bytes()).unwrap();
        v.set_owner(sh, 50, 50).unwrap();
        let home = v.mkdir("/", "/home", 0o755).unwrap();
        v.set_owner(home, 0, 0).unwrap();
        let ah = v.mkdir("/", "/home/alice", 0o755).unwrap();
        v.set_owner(ah, 1000, 100).unwrap();
    }

    assert_eq!(
        auth.authenticate("alice", b"wrong", 0, &mut scratch),
        Err(AuthError::Denied)
    );
    let alice = auth
        .authenticate("alice", b"wonderland", 0, &mut scratch)
        .unwrap();
    let slot = fs.open_session(7, alice).unwrap();
    let mut buf = vec![0u8; BUF_SIZE];

    let r = fs.handle(
        slot,
        Request::Open {
            flags: O_READ,
            path: "/etc/shadow",
        },
        &mut buf,
    );
    assert_eq!(
        r.status, EACCES,
        "a logged-in user cannot read the password database"
    );
    let r = fs.handle(
        slot,
        Request::Open {
            flags: O_WRITE | O_CREATE,
            path: "/home/alice/notes",
        },
        &mut buf,
    );
    assert_eq!(r.status, OK);
    let st = fs.vfs().stat("/", "/home/alice/notes", true).unwrap();
    assert_eq!((st.uid, st.gid), (1000, 100));
    let r = fs.handle(
        slot,
        Request::Open {
            flags: O_WRITE | O_CREATE,
            path: "/etc/evil",
        },
        &mut buf,
    );
    assert_eq!(r.status, EACCES);

    let root = auth.authenticate("root", b"toor", 0, &mut scratch).unwrap();
    let rs = fs.open_session(8, root).unwrap();
    assert_eq!(
        fs.handle(
            rs,
            Request::Open {
                flags: O_READ,
                path: "/etc/shadow"
            },
            &mut buf
        )
        .status,
        OK
    );
    // the service account has no password login at all
    assert_eq!(
        auth.authenticate("authd", b"", 0, &mut scratch),
        Err(AuthError::Denied)
    );
}
