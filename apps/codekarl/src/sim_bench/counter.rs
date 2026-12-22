//! What the process has cost so far, as the operating system counts it.

use std::ops::{Add, AddAssign};

/// What a stretch of work cost, or what the process has cost since it began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Cost {
    pub(crate) instructions: u64,
    pub(crate) cycles: u64,
    pub(crate) cpu_ns: u64,
    pub(crate) wall_ns: u64,
}

impl Cost {
    /// What was spent between `earlier` and this reading; none if a count went backwards.
    pub(crate) fn since(self, earlier: Self) -> Option<Self> {
        Some(Self {
            instructions: self.instructions.checked_sub(earlier.instructions)?,
            cycles: self.cycles.checked_sub(earlier.cycles)?,
            cpu_ns: self.cpu_ns.checked_sub(earlier.cpu_ns)?,
            wall_ns: self.wall_ns.checked_sub(earlier.wall_ns)?,
        })
    }
}

impl Add for Cost {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            instructions: self.instructions + other.instructions,
            cycles: self.cycles + other.cycles,
            cpu_ns: self.cpu_ns + other.cpu_ns,
            wall_ns: self.wall_ns + other.wall_ns,
        }
    }
}

impl AddAssign for Cost {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl std::iter::Sum for Cost {
    fn sum<I: Iterator<Item = Self>>(costs: I) -> Self {
        costs.fold(Self::default(), Add::add)
    }
}

/// Reads what the process has cost so far.
pub(crate) trait Counter: Send + Sync {
    /// The counts now.
    ///
    /// # Errors
    /// Why they cannot be read.
    fn read(&self) -> Result<Cost, String>;
}

/// The counts macOS keeps of this process.
#[cfg(target_os = "macos")]
pub(crate) struct ProcessCounter {
    process: libc::c_int,
    /// How many units of the operating system's processor times make a second.
    units_per_second: u64,
    began: std::time::Instant,
}

#[cfg(target_os = "macos")]
impl ProcessCounter {
    /// The counter, with `units_per_second` the machine's `hw.tbfrequency`.
    pub(crate) fn new(units_per_second: u64) -> Result<Self, String> {
        if units_per_second == 0 {
            return Err("the processor's time base is zero".to_owned());
        }
        Ok(Self {
            process: libc::c_int::try_from(std::process::id())
                .map_err(|error| error.to_string())?,
            units_per_second,
            began: std::time::Instant::now(),
        })
    }
}

#[cfg(target_os = "macos")]
impl Counter for ProcessCounter {
    fn read(&self) -> Result<Cost, String> {
        let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
        // SAFETY: `RUSAGE_INFO_V4` makes the call write one `rusage_info_v4` to the buffer it is given, which is exactly that and
        // outlives the call; a failure is reported through the return value, which is checked below.
        let result = unsafe {
            libc::proc_pid_rusage(self.process, libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast())
        };
        if result != 0 {
            return Err(format!(
                "cannot read the process's counters: {}",
                std::io::Error::last_os_error()
            ));
        }
        // SAFETY: every field is an integer or an array of them, for which the zeroes it began as are a value, and the call succeeded.
        let info = unsafe { info.assume_init() };
        if info.ri_instructions == 0 || info.ri_cycles == 0 {
            return Err("this machine does not count instructions and cycles".to_owned());
        }
        let units = u128::from(info.ri_user_time) + u128::from(info.ri_system_time);
        Ok(Cost {
            instructions: info.ri_instructions,
            cycles: info.ri_cycles,
            cpu_ns: u64::try_from(units * 1_000_000_000 / u128::from(self.units_per_second))
                .map_err(|error| error.to_string())?,
            wall_ns: u64::try_from(self.began.elapsed().as_nanos())
                .map_err(|error| error.to_string())?,
        })
    }
}
