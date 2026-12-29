use std::time::Duration;
#[derive(Default)]
pub(super) struct Options {
    pub terminal_demo: bool,
    pub rate: Option<u32>,
    pub log: Option<std::fs::File>,
    pub seconds: Option<Duration>,
}

impl Options {
    pub(super) fn read() -> Result<Self, Box<dyn std::error::Error>> {
        let mut options = Self::default();
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--terminal-demo" => options.terminal_demo = true,
                "--rate" => {
                    let rate = args.next().ok_or("Expected --rate N")?.parse()?;
                    if !(1..=240).contains(&rate) {
                        return Err("Rate must be between 1 and 240".into());
                    }
                    options.rate = Some(rate);
                }
                "--log" => {
                    options.log = Some(std::fs::File::create(
                        args.next().ok_or("Expected --log FILE")?,
                    )?)
                }
                "--seconds" => {
                    options.seconds = Some(Duration::try_from_secs_f64(
                        args.next().ok_or("Expected --seconds N")?.parse()?,
                    )?)
                }
                _ => return Err(format!("Unknown option {arg}").into()),
            }
        }
        Ok(options)
    }
}
