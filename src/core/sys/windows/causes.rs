//! Qué quiere decir cada número de error de Windows.

use windows_sys::Win32::Foundation::*;

use crate::core::cause::Cause;

/// El primero de cada causa es el que se usa al crear uno.
pub const CODES: &[(Cause, &[i32])] = &[
    (Cause::Denied, &[ERROR_ACCESS_DENIED as i32]),
    (Cause::InUse, &[ERROR_SHARING_VIOLATION as i32, ERROR_LOCK_VIOLATION as i32]),
    (Cause::Full, &[ERROR_DISK_FULL as i32, ERROR_HANDLE_DISK_FULL as i32]),
    (Cause::Cancelled, &[ERROR_REQUEST_ABORTED as i32]),
    (Cause::Declined, &[ERROR_CANCELLED as i32]),
    (Cause::NoSymlinks, &[ERROR_PRIVILEGE_NOT_HELD as i32]),
    (
        Cause::NoDrive,
        &[
            ERROR_NOT_READY as i32, ERROR_BAD_NETPATH as i32, ERROR_DEV_NOT_EXIST as i32, ERROR_NETNAME_DELETED as i32, ERROR_BAD_NET_NAME as i32,
            ERROR_DEVICE_NOT_CONNECTED as i32,
        ],
    ),
    (
        Cause::BadDrive,
        &[ERROR_WRITE_PROTECT as i32, ERROR_CRC as i32, ERROR_IO_DEVICE as i32, ERROR_FILE_CORRUPT as i32, ERROR_DEVICE_HARDWARE_ERROR as i32],
    ),
    (Cause::BadName, &[ERROR_INVALID_NAME as i32, ERROR_FILENAME_EXCED_RANGE as i32]),
    (Cause::NotAFolder, &[ERROR_DIRECTORY as i32]),
    (Cause::Exists, &[ERROR_ALREADY_EXISTS as i32, ERROR_FILE_EXISTS as i32]),
    (Cause::Missing, &[ERROR_FILE_NOT_FOUND as i32, ERROR_PATH_NOT_FOUND as i32]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Los números que la Ayuda reconocía cuando iban escritos en ella.
    #[test]
    fn no_number_was_lost() {
        let mut all: Vec<i32> = CODES.iter().flat_map(|(_, codes)| codes.iter().copied()).collect();
        all.sort_unstable();
        assert_eq!(all, [2, 3, 5, 19, 21, 23, 32, 33, 39, 53, 55, 64, 67, 80, 112, 123, 183, 206, 267, 483, 1117, 1167, 1223, 1235, 1314, 1392]);
    }
}
