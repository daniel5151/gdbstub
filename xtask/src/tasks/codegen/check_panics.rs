use crate::Xtask;
use crate::XtaskCtx;
use crate::util::example_no_std::Build;
use crate::util::example_no_std::REPO;
use crate::util::example_no_std::TARGETS;
use crate::util::example_no_std::check_targets;
use crate::util::example_no_std::is_alloc;
use clap::Parser;
use object::Object;
use object::ObjectSection;
use object::ObjectSymbol;
use std::collections::BTreeSet;
use xshell::Shell;
use zerocopy::FromBytes;
use zerocopy::little_endian::U32;
use zerocopy::little_endian::U64;

const OPT_LEVELS: [&str; 3] = ["s", "z", "3"];

/// Check that `example_no_std` can't panic, on a few targets and opt-levels
#[derive(Parser)]
pub struct CheckPanics {}

impl Xtask for CheckPanics {
    fn run(self, ctx: XtaskCtx) -> anyhow::Result<()> {
        let sh = Shell::new()?;
        check_targets(&sh, &TARGETS)?;

        // report every panic in one go
        let mut found = false;
        for target in TARGETS {
            for opt_level in OPT_LEVELS {
                let elf = Build {
                    opt_level: Some(opt_level.into()),
                    ..Build::new(&ctx, target)
                }
                .run(&sh)?;
                let elf = fs_err::read(elf)?;
                let elf = object::File::parse(&*elf)?;

                // or else not finding any panic symbols wouldn't mean much
                if !elf.symbols().any(|sym| sym.name() == Ok("_start")) {
                    anyhow::bail!("no symbols in the `{target}` build");
                }

                // there are two ways to notice a panic. Its location is the
                // useful one, as it says where the panic is, but finding those
                // relies on the layout of `core::panic::Location`, which isn't
                // guaranteed. Were a new version of rustc to change it, none
                // would be found, and the check would pass no matter what. Code
                // that panics also calls into `core::panicking`, so its symbols
                // (`9panicking`, as mangled) serve as a second opinion.
                let has_symbol = elf
                    .symbols()
                    .any(|sym| sym.name().is_ok_and(|name| name.contains("9panicking")));
                let locations = match elf.is_64() {
                    true => panic_locations::<U64>(&elf)?,
                    false => panic_locations::<U32>(&elf)?,
                };
                if !has_symbol && locations.is_empty() {
                    continue;
                }

                found = true;
                let mut msg = format!("`{target}` can panic at opt-level `{opt_level}`:");
                for (file, line, col) in &locations {
                    msg += &format!("\n    {file}:{line}:{col}");
                }
                if locations.is_empty() {
                    msg += "\n    (no panic locations found, check the asm)";
                }
                log::error!("{msg}");
            }
        }
        if found {
            anyhow::bail!("found panics in `example_no_std`");
        }

        log::info!("no panics in `example_no_std`");
        Ok(())
    }
}

/// A `core::panic::Location`, with `P` being the size of a pointer. All of
/// `TARGETS` are little-endian.
#[derive(FromBytes)]
#[repr(C)]
struct RawLocation<P> {
    // `file: &str`
    file_ptr: P,
    file_len: P,
    line: U32,
    col: U32,
}

/// The `(file, line, column)` of every `core::panic::Location` in `elf`.
///
/// These get passed to anything that can panic, so they point at the code
/// that's responsible, and finding them doesn't depend on the architecture.
fn panic_locations<P: FromBytes + Into<u64>>(
    elf: &object::File<'_>,
) -> anyhow::Result<BTreeSet<(String, u32, u32)>> {
    let sections = elf
        .sections()
        .filter(is_alloc)
        .map(|section| Ok((section.address(), section.data()?)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    // the bytes that a `&str` points at
    let deref = |ptr: u64, len: u64| {
        sections.iter().find_map(|&(address, data)| {
            let start = usize::try_from(ptr.checked_sub(address)?).ok()?;
            data.get(start..start.checked_add(usize::try_from(len).ok()?)?)
        })
    };

    let mut locations = BTreeSet::new();
    for &(address, data) in &sections {
        // there's no telling where they are, so try every aligned offset
        let start = usize::try_from(address.next_multiple_of(4) - address)?;
        let candidates = (start..data.len())
            .step_by(4)
            .map_while(|offset| RawLocation::<P>::read_from_prefix(&data[offset..]).ok());
        for (location, _) in candidates {
            let (line, col) = (location.line.get(), location.col.get());
            if line == 0 || col == 0 {
                continue;
            }
            let Some(file) = deref(location.file_ptr.into(), location.file_len.into()) else {
                continue;
            };
            if !file.ends_with(b".rs") {
                continue;
            }

            let file = String::from_utf8_lossy(file);
            // relative to the root of the repo
            let file = match file.strip_prefix(REPO) {
                Some(file) => file.trim_start_matches('/').into(),
                // the files of `example_no_std` itself
                None if !file.starts_with('/') => format!("example_no_std/{file}"),
                None => file.into_owned(),
            };
            locations.insert((file, line, col));
        }
    }
    Ok(locations)
}
