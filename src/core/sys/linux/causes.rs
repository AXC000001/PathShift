//! Qué quiere decir cada número de error de Linux. Los mismos números dicen otra cosa en Windows.

use rustix::io::Errno;

use crate::core::cause::Cause;

/// El primero de cada causa es el que se usa al crear uno. Faltan `Declined` y `NoSymlinks`: aquí no pasan.
pub const CODES: &[(Cause, &[i32])] = &[
    (Cause::Denied, &[Errno::ACCESS.raw_os_error(), Errno::PERM.raw_os_error()]),
    (Cause::InUse, &[Errno::BUSY.raw_os_error(), Errno::TXTBSY.raw_os_error(), Errno::AGAIN.raw_os_error()]),
    (Cause::Full, &[Errno::NOSPC.raw_os_error(), Errno::DQUOT.raw_os_error()]),
    (Cause::Cancelled, &[Errno::CANCELED.raw_os_error()]),
    (
        Cause::NoDrive,
        &[
            Errno::NODEV.raw_os_error(), Errno::NXIO.raw_os_error(), Errno::NOMEDIUM.raw_os_error(), Errno::NOTCONN.raw_os_error(), Errno::STALE.raw_os_error(),
            Errno::HOSTDOWN.raw_os_error(), Errno::HOSTUNREACH.raw_os_error(), Errno::TIMEDOUT.raw_os_error(),
        ],
    ),
    (Cause::BadDrive, &[Errno::IO.raw_os_error(), Errno::ROFS.raw_os_error(), Errno::UCLEAN.raw_os_error()]),
    (Cause::BadName, &[Errno::NAMETOOLONG.raw_os_error(), Errno::ILSEQ.raw_os_error()]),
    (Cause::NotAFolder, &[Errno::NOTDIR.raw_os_error()]),
    (Cause::Exists, &[Errno::EXIST.raw_os_error(), Errno::NOTEMPTY.raw_os_error()]),
    (Cause::Missing, &[Errno::NOENT.raw_os_error()]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Los que en Windows significan otra cosa.
    #[test]
    fn the_numbers_are_the_ones_of_linux() {
        for (code, cause) in [(5, Cause::BadDrive), (39, Cause::Exists), (2, Cause::Missing), (28, Cause::Full), (13, Cause::Denied)] {
            assert_eq!(Cause::of_code(code), Some(cause), "{code}");
        }
        // «En uso» en Windows; aquí, «tubería rota», que no es de archivos.
        assert_eq!(Cause::of_code(32), None);
    }
}
