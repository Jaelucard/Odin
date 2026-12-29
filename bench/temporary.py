from contextlib import contextmanager
import errno
import os
import sys
import tempfile
import time

__all__ = ["owned_directory"]

_TRANSIENT_WINERRORS = frozenset((5, 32, 33, 145, 1224))
_DEFAULT_TIMEOUT = 10.0
_DEFAULT_INTERVAL = 0.1


def _validate_timing(timeout, interval):
    if isinstance(timeout, bool) or not isinstance(timeout, (int, float)) or not (0 <= timeout <= 10.0):
        raise ValueError("cleanup timeout must be between 0 and 10 seconds")
    if isinstance(interval, bool) or not isinstance(interval, (int, float)) or not (interval > 0):
        raise ValueError("cleanup interval must be positive")


def _is_transient(error):
    if sys.platform != "win32":
        return False
    return getattr(error, "winerror", None) in _TRANSIENT_WINERRORS or error.errno == errno.ENOTEMPTY


def _cleanup(directory, *, timeout=_DEFAULT_TIMEOUT, interval=_DEFAULT_INTERVAL):
    if not isinstance(directory, tempfile.TemporaryDirectory):
        raise TypeError("cleanup requires an owned TemporaryDirectory")
    if getattr(directory, "_ignore_cleanup_errors", False):
        raise ValueError("owned TemporaryDirectory cannot ignore cleanup errors")
    _validate_timing(timeout, interval)
    path = directory.name
    deadline = time.monotonic() + timeout
    while True:
        try:
            directory.cleanup()
            try:
                os.lstat(path)
            except FileNotFoundError:
                return
        except OSError as error:
            if not _is_transient(error):
                raise
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise
            time.sleep(min(interval, remaining))
            continue
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise OSError(errno.ENOTEMPTY, "temporary directory was not removed", path)
        time.sleep(min(interval, remaining))


@contextmanager
def owned_directory(prefix=None, *, dir=None, timeout=_DEFAULT_TIMEOUT, interval=_DEFAULT_INTERVAL):
    _validate_timing(timeout, interval)
    if prefix is not None and not isinstance(prefix, str):
        raise TypeError("prefix must be a string")
    if dir is not None and isinstance(dir, bytes):
        raise TypeError("dir must be a string or path")
    directory = tempfile.TemporaryDirectory(prefix=prefix, dir=dir)
    primary = None
    try:
        yield directory.name
    except BaseException as error:
        primary = error
        raise
    finally:
        try:
            _cleanup(directory, timeout=timeout, interval=interval)
        except BaseException as cleanup_error:
            if primary is None:
                raise
            primary.add_note(
                f"temporary directory cleanup failed: {type(cleanup_error).__name__}: {cleanup_error}"
            )
