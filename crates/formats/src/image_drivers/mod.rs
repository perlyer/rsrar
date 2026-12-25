//! Pure-Rust Read-Only drivers for disk images and packages:
//! ISO 9660 / UDF (`isomage`), CAB (`cab`), MSI/CFB (`cfb`), DEB (`ar`+`tar`),
//! RPM (`rpm`+`cpio newc`), SquashFS / AppImage (`backhand`), and DMG (`udif`).

mod cab_cfb;
mod dmg;
mod iso;
mod linux_pkg;
mod squashfs;

pub use cab_cfb::{CabArchiveReader, CfbArchiveReader};
pub use dmg::DmgArchiveReader;
pub use iso::IsoArchiveReader;
pub use linux_pkg::{CpioEntry, DebArchiveReader, RpmArchiveReader, parse_cpio_newc};
pub use squashfs::SquashFsArchiveReader;
