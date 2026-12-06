//! Error types.

/// Failure reported by a [`crate::BlockDevice`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoError {
    /// The block number is at or past the end of the device.
    OutOfRange,
    /// The device failed the request (hardware error, or the device is gone).
    Device,
}

/// Every way a filesystem call can fail. Nothing is ever papered over: damaged on-disk state is
/// reported as [`Error::Checksum`] or [`Error::Corrupt`], never as empty or default data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The block device failed.
    Io(IoError),
    /// The block's checksum (which covers its own address) does not match: bit rot, torn write or
    /// misdirected write.
    Checksum {
        /// Address of the block that failed verification.
        block: u32,
    },
    /// A block has a valid checksum but its contents break a filesystem invariant.
    Corrupt(&'static str),
    /// The device does not hold a usable filesystem, or its geometry is unusable.
    BadSuperblock(&'static str),
    /// The device is too small, or too large (more than 2^32 blocks), for the requested layout.
    BadGeometry(&'static str),
    /// Path component does not exist.
    NotFound,
    /// Target name already exists.
    Exists,
    /// A path component, or the operand, is not a directory.
    NotDir,
    /// The operand is a directory but a file was required.
    IsDir,
    /// Directory is not empty.
    NotEmpty,
    /// A name is longer than [`crate::NAME_MAX`] bytes.
    NameTooLong,
    /// A path is longer than [`crate::PATH_MAX`] bytes.
    PathTooLong,
    /// Empty name, name containing NUL or '/', or `.` / `..` used where a new name is required.
    InvalidName,
    /// Path is not absolute.
    InvalidPath,
    /// A directory cannot be moved into its own subtree.
    RenameIntoSelf,
    /// No free data blocks.
    NoSpace,
    /// No free inodes.
    NoInodes,
    /// The file would exceed [`crate::MAX_FILE_SIZE`].
    FileTooBig,
    /// The link count would overflow.
    TooManyLinks,
    /// One operation touched more metadata blocks than the journal can hold; nothing was changed.
    TxnTooLarge,
    /// The handle is not open on this filesystem.
    BadHandle,
    /// An earlier commit failed part-way: the in-memory view is untrustworthy. Drop the `Fs`,
    /// remount (which replays the journal) and retry.
    Poisoned,
}

impl From<IoError> for Error {
    fn from(e: IoError) -> Self {
        Error::Io(e)
    }
}
