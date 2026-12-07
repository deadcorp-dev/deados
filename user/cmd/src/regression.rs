//! Runs the real interpreter against command failures and explicit/implicit EXIT.
use super::*;

fn require(ok: bool, code: u32) {
    if !ok {
        unsafe { ExitProcess(code) }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn start() -> ! {
    unsafe {
        require(AllocConsole() != 0, 70);
        let mut shell = Shell {
            out: GetStdHandle(-11i32 as u32),
            code: 0,
            echo: true,
        };
        require(
            shell
                .execute("cd C:\\DeadOS-No-Such-Status-Probe-3924")
                .is_none()
                && shell.code == 1,
            71,
        );
        require(shell.execute("exit") == Some(1), 72);
        require(shell.execute("exit 7") == Some(7), 73);
        require(
            shell.execute("echo success").is_none() && shell.code == 0,
            74,
        );
        require(shell.execute("exit") == Some(0), 75);
        require(
            shell.execute("echo unsupported | ver").is_none() && shell.code == 1,
            76,
        );
        require(shell.execute("  ").is_none() && shell.code == 1, 77);
        require(shell.execute("exit") == Some(1), 78);
        require(FreeConsole() != 0, 79);
        ExitProcess(0)
    }
}
