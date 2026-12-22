use std::time::Duration;

const STEP: usize = 4;
const LIMIT: u32 = 8;
const ATTEMPTS: usize = 6;
const GIVE_UP: Duration = Duration::from_secs(10);

pub(crate) fn timed<T>(work: impl FnOnce() -> T) -> (Duration, T) {
    let started = CpuTimer::start();
    let result = work();
    (started.elapsed(), result)
}

pub(crate) struct CpuTimer(Duration);

impl CpuTimer {
    pub(crate) fn start() -> CpuTimer {
        CpuTimer(cpu_time())
    }

    pub(crate) fn elapsed(&self) -> Duration {
        cpu_time().saturating_sub(self.0)
    }
}

#[cfg(unix)]
fn cpu_time() -> Duration {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

#[cfg(not(unix))]
fn cpu_time() -> Duration {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed()
}

pub(crate) fn assert_linear(small: usize, cost: impl FnMut(usize) -> Duration) {
    if let Err((at_small, at_large)) = grows_linearly(small, cost) {
        panic!("{small} took {at_small:?} and {} took {at_large:?}, more than {LIMIT} times as long", small * STEP);
    }
}

pub(crate) fn assert_within(limit: Duration, mut cost: impl FnMut() -> Duration) {
    let best = fastest(limit, &mut cost);
    assert!(best <= limit, "the fastest of {ATTEMPTS} runs took {best:?}, over {limit:?}");
}

fn grows_linearly(small: usize, mut cost: impl FnMut(usize) -> Duration) -> Result<(), (Duration, Duration)> {
    let (mut at_small, mut at_large) = (Duration::MAX, Duration::MAX);
    for _ in 0..ATTEMPTS {
        at_small = at_small.min(cost(small));
        at_large = at_large.min(cost(small * STEP));
        at_small = at_small.min(cost(small));
        if at_large <= at_small * LIMIT {
            return Ok(());
        }
        if at_large > GIVE_UP {
            break;
        }
    }
    Err((at_small, at_large))
}

fn fastest(limit: Duration, cost: &mut impl FnMut() -> Duration) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..ATTEMPTS {
        best = best.min(cost());
        if best <= limit {
            break;
        }
    }
    best
}

#[test]
fn growth_tells_linear_from_quadratic() {
    let micros = |n: usize| Duration::from_micros(n as u64);
    assert_eq!(grows_linearly(1000, |n| micros(50 + 3 * n)), Ok(()));
    assert_eq!(grows_linearly(1000, |n| micros(n * n.ilog2() as usize)), Ok(()));
    assert_eq!(grows_linearly(1000, |n| micros(n * n / 100)), Err((micros(10_000), micros(160_000))));
    let mut runs = 0;
    let busy_at_first = |n: usize| {
        runs += 1;
        micros(if runs <= 4 && n > 1000 { 100 * n } else { n })
    };
    assert_eq!(grows_linearly(1000, busy_at_first), Ok(()), "a slow run is measured again");
    let mut costs = [900, 700, 80, 1].into_iter();
    assert_eq!(fastest(micros(100), &mut || micros(costs.next().unwrap())), micros(80));
    assert_eq!(fastest(micros(100), &mut || micros(500)), micros(500));
}
