use std::{
  collections::{
    BTreeMap,
    BTreeSet,
  },
  fs,
  io::{
    BufRead,
    BufReader,
  },
  path::{
    Path,
    PathBuf,
  },
  process::Command as ProcCommand,
  time::{
    SystemTime,
    UNIX_EPOCH,
  },
};

use jiff::{
  Timestamp,
  civil::Date,
  tz::TimeZone,
};
use pound::Parse;
use serde::{
  Deserialize,
  Serialize,
};
use serde_json::Value;
use smfh_core::manifest::{
  File,
  FileKind,
  Manifest,
};
use tracing::{
  debug,
  info,
  level_filters::LevelFilter,
  trace,
  warn,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verbosity {
  Error,
  Warn,
  Info,
  Debug,
  Trace,
}

impl Verbosity {
  fn parse(value: &str) -> Result<Self, String> {
    match value {
      "error" => Ok(Self::Error),
      "warn" | "warning" => Ok(Self::Warn),
      "info" => Ok(Self::Info),
      "debug" => Ok(Self::Debug),
      "trace" => Ok(Self::Trace),
      _ => {
        Err(format!(
          "invalid verbosity '{value}'; expected error, warn, info, debug, or \
           trace"
        ))
      },
    }
  }

  fn level_filter(self) -> LevelFilter {
    match self {
      Self::Error => LevelFilter::ERROR,
      Self::Warn => LevelFilter::WARN,
      Self::Info => LevelFilter::INFO,
      Self::Debug => LevelFilter::DEBUG,
      Self::Trace => LevelFilter::TRACE,
    }
  }
}

#[derive(Parse, Debug)]
#[pound(name = "hjem", version = "0.1.0")]
/// Hjem standalone CLI.
struct Cli {
  /// Diagnostic verbosity: error, warn, info, debug, or trace. Repeated `-v`
  /// flags select info (`-v`), debug (`-vv`), or trace (`-vvv` and above).
  #[pound(long, default = "warn")]
  verbosity: String,
  #[pound(subcommand)]
  command:   Command,
}

#[derive(Parse, Debug)]
enum Command {
  Standalone {
    #[pound(subcommand)]
    command: StandaloneCommand,
  },
  Internal {
    #[pound(subcommand)]
    command: InternalCommand,
  },
  Manifest {
    #[pound(subcommand)]
    command: ManifestCommand,
  },
  Activate {
    #[pound(long)]
    manifest: PathBuf,
    #[pound(long)]
    state:    PathBuf,
    #[pound(long, default = ".backup-")]
    prefix:   String,
    #[pound(long)]
    impure:   bool,
    #[pound(long)]
    json:     bool,
  },
}

#[derive(Parse, Debug)]
enum ManifestCommand {
  Validate {
    #[pound(long)]
    manifest: PathBuf,
    #[pound(long)]
    impure:   bool,
    #[pound(long)]
    json:     bool,
  },
  Diff {
    #[pound(long = "new")]
    new_manifest: PathBuf,
    #[pound(long = "old")]
    old_manifest: PathBuf,
    #[pound(long)]
    impure:       bool,
    #[pound(long)]
    json:         bool,
  },
}

#[derive(Parse, Debug)]
enum InternalCommand {
  ValidateManifest {
    #[pound(long)]
    manifest: PathBuf,
    #[pound(long)]
    impure:   bool,
    #[pound(long)]
    json:     bool,
  },
  Activate {
    #[pound(long)]
    manifest:          PathBuf,
    #[pound(long)]
    state:             PathBuf,
    #[pound(long)]
    skip_state_update: bool,
    #[pound(long)]
    actions_file:      Option<PathBuf>,
    #[pound(long, default = ".backup-")]
    prefix:            String,
    #[pound(long)]
    impure:            bool,
    #[pound(long)]
    external_linker:   Option<PathBuf>,
    #[pound(long = "linker-arg")]
    linker_args:       Vec<String>,
    #[pound(long)]
    json:              bool,
  },
  ReloadActions {
    #[pound(long)]
    actions_file:            Option<PathBuf>,
    #[pound(long)]
    old_manifest:            Option<PathBuf>,
    #[pound(long)]
    new_manifest:            Option<PathBuf>,
    #[pound(long)]
    impure:                  bool,
    #[pound(long)]
    user:                    String,
    #[pound(long)]
    require_running_systemd: bool,
    #[pound(long)]
    json:                    bool,
  },
  UpdateState {
    #[pound(long)]
    manifest: PathBuf,
    #[pound(long)]
    state:    PathBuf,
    #[pound(long)]
    json:     bool,
  },
  CleanupState {
    #[pound(long)]
    state_dir:     PathBuf,
    #[pound(long = "enabled-user")]
    enabled_users: Vec<String>,
    #[pound(long)]
    json:          bool,
  },
}

#[derive(Parse, Debug)]
enum StandaloneCommand {
  Init {
    #[pound(long)]
    dir:      Option<PathBuf>,
    #[pound(long)]
    no_flake: bool,
    #[pound(long)]
    switch:   bool,
  },
  Switch {
    #[pound(long)]
    manifest:        Option<PathBuf>,
    #[pound(long)]
    config:          Option<PathBuf>,
    #[pound(long)]
    flake:           Option<String>,
    #[pound(long)]
    flake_attr:      Option<String>,
    #[pound(long)]
    store_path:      Option<PathBuf>,
    #[pound(long)]
    state_dir:       Option<PathBuf>,
    #[pound(long)]
    rollback:        bool,
    #[pound(long)]
    external_linker: Option<PathBuf>,
    #[pound(long = "linker-arg")]
    linker_args:     Vec<String>,
    #[pound(long, default = ".backup-")]
    prefix:          String,
    #[pound(long)]
    impure:          bool,
  },
  Build {
    #[pound(long)]
    manifest:   Option<PathBuf>,
    #[pound(long)]
    config:     Option<PathBuf>,
    #[pound(long)]
    flake:      Option<String>,
    #[pound(long)]
    flake_attr: Option<String>,
    #[pound(long)]
    store_path: Option<PathBuf>,
    #[pound(long)]
    state_dir:  Option<PathBuf>,
    #[pound(long)]
    impure:     bool,
  },
  Generations {
    #[pound(long)]
    state_dir: Option<PathBuf>,
  },
  RemoveGenerations {
    ids:       Vec<String>,
    #[pound(long)]
    state_dir: Option<PathBuf>,
  },
  Rollback {
    #[pound(long)]
    state_dir:       Option<PathBuf>,
    #[pound(long)]
    generation:      Option<String>,
    #[pound(long)]
    external_linker: Option<PathBuf>,
    #[pound(long = "linker-arg")]
    linker_args:     Vec<String>,
    #[pound(long, default = ".backup-")]
    prefix:          String,
    #[pound(long)]
    impure:          bool,
  },
  ExpireGenerations {
    timestamp: Option<String>,
    #[pound(long)]
    keep_last: Option<usize>,
    #[pound(long)]
    state_dir: Option<PathBuf>,
  },
}

#[derive(Serialize, Deserialize, Clone)]
struct TriggerAction {
  action: String,
  unit:   String,
  reason: String,
}

#[derive(Serialize, Deserialize)]
struct ActivateResult {
  mode:    String,
  actions: Vec<TriggerAction>,
}

#[derive(Serialize)]
struct ValidateResult {
  ok:         bool,
  file_count: usize,
  version:    u64,
}

#[derive(Serialize)]
struct DiffResult {
  ok:      bool,
  changed: bool,
}

#[derive(Serialize)]
struct CleanupResult {
  removed: Vec<String>,
}

#[derive(Serialize)]
struct ReloadResult {
  skipped: bool,
  reason:  Option<String>,
  applied: usize,
}

pub fn run() -> Result<(), String> {
  let cli = parse_multicall_cli();
  Verbosity::parse(&cli.verbosity)?;
  cli.command.run()
}

/// Returns the diagnostic level requested by the current command line.
pub fn diagnostic_level() -> LevelFilter {
  parse_multicall_args(std::env::args())
    .ok()
    .and_then(|cli| Verbosity::parse(&cli.verbosity).ok())
    .map(Verbosity::level_filter)
    .unwrap_or(LevelFilter::WARN)
}

impl Command {
  fn run(self) -> Result<(), String> {
    match self {
      Self::Manifest { command } => command.run(),
      Command::Activate {
        manifest,
        state,
        prefix,
        impure,
        json,
      } => {
        let verified = Manifest::load(&manifest, impure)?;
        ActivateArgs {
          manifest,
          state,
          update_state: true,
          actions_file: None,
          prefix,
          impure,
          external_linker: None,
          linker_args: Vec::new(),
          json,
        }
        .run(verified)
      },
      Self::Internal { command } => command.run(),
      Self::Standalone { command } => command.run(),
    }
  }
}

fn parse_multicall_cli() -> Cli {
  match parse_multicall_args(std::env::args()) {
    Ok(cli) => cli,
    Err(error) => error.exit(),
  }
}

fn parse_multicall_args(
  args: impl IntoIterator<Item = String>,
) -> Result<Cli, pound::Error> {
  let mut args = args.into_iter();
  let program = args.next();
  let prog_name = program
    .as_deref()
    .and_then(|prog| Path::new(prog).file_name())
    .and_then(|name| name.to_str())
    .unwrap_or_default();
  let mut remapped = args.collect::<Vec<_>>();

  match prog_name {
    "hjem-internal" => remapped.insert(0, "internal".to_string()),
    "hjem-standalone" => remapped.insert(0, "standalone".to_string()),
    _ => {},
  }
  normalize_short_verbosity(&mut remapped);
  normalize_expire_timestamp(&mut remapped);
  Cli::try_parse_from(remapped.iter().map(String::as_str))
}

fn normalize_short_verbosity(args: &mut Vec<String>) {
  let mut short_verbosity = 0;
  let mut after_separator = false;
  args.retain(|arg| {
    if arg == "--" {
      after_separator = true;
      return true;
    }
    if !after_separator
      && let Some(short) = arg.strip_prefix('-')
      && !short.is_empty()
      && short.bytes().all(|byte| byte == b'v')
    {
      short_verbosity += short.len();
      return false;
    }
    true
  });

  if short_verbosity > 0 {
    let verbosity = match short_verbosity {
      1 => "info",
      2 => "debug",
      _ => "trace",
    };
    args.insert(0, format!("--verbosity={verbosity}"));
  }
}

fn normalize_expire_timestamp(args: &mut Vec<String>) {
  let Some(command_index) = args
    .windows(2)
    .position(|args| args == ["standalone", "expire-generations"])
  else {
    return;
  };

  let Some(timestamp_index) = args[command_index + 2..]
    .iter()
    .position(|arg| {
      arg.starts_with('-')
        && arg.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
    })
    .map(|index| command_index + 2 + index)
  else {
    return;
  };
  args.insert(timestamp_index, "--".to_string());
}

impl ManifestCommand {
  fn run(self) -> Result<(), String> {
    match self {
      Self::Validate {
        manifest,
        impure,
        json,
      } => {
        let m = Manifest::load(&manifest, impure)?;
        if json {
          print_json(&ValidateResult {
            ok:         true,
            file_count: m.files.len(),
            version:    m.version,
          })?;
        } else {
          println!("ok");
        }
        Ok(())
      },
      Self::Diff {
        new_manifest,
        old_manifest,
        impure,
        json,
      } => {
        let current = Manifest::load(&new_manifest, impure)?;
        let changed = !current.equivalent_to(&old_manifest, impure)?;
        if json {
          print_json(&DiffResult { ok: true, changed })?;
        } else if changed {
          println!("changed");
        } else {
          println!("unchanged");
        }
        Ok(())
      },
    }
  }
}

impl InternalCommand {
  fn run(self) -> Result<(), String> {
    match self {
      Self::ValidateManifest {
        manifest,
        impure,
        json,
      } => {
        let m = Manifest::load(&manifest, impure)?;
        if json {
          print_json(&ValidateResult {
            ok:         true,
            file_count: m.files.len(),
            version:    m.version,
          })?;
        }
        Ok(())
      },
      Self::Activate {
        manifest,
        state,
        skip_state_update,
        actions_file,
        prefix,
        impure,
        external_linker,
        linker_args,
        json,
      } => {
        let verified = Manifest::load(&manifest, impure)?;
        ActivateArgs {
          manifest,
          state,
          update_state: !skip_state_update,
          actions_file,
          prefix,
          impure,
          external_linker,
          linker_args,
          json,
        }
        .run(verified)
      },
      Self::ReloadActions {
        actions_file,
        old_manifest,
        new_manifest,
        impure,
        user,
        require_running_systemd,
        json,
      } => {
        ReloadActionsArgs {
          actions_file,
          old_manifest,
          new_manifest,
          impure,
          user,
          require_running_systemd,
          json,
        }
        .run()
      },
      Self::UpdateState {
        manifest,
        state,
        json,
      } => run_update_state(&manifest, &state, json),
      Self::CleanupState {
        state_dir,
        enabled_users,
        json,
      } => run_cleanup_state(&state_dir, &enabled_users, json),
    }
  }
}

impl StandaloneCommand {
  fn run(self) -> Result<(), String> {
    match self {
      Self::Init {
        dir,
        no_flake,
        switch,
      } => {
        let conf_dir = standalone_config_dir(dir)?;
        fs::create_dir_all(&conf_dir).map_err(|e| e.to_string())?;

        let home_nix = conf_dir.join("hjem.nix");
        let mut created_files = Vec::new();
        if !home_nix.exists() {
          let example = conf_dir.join("dotfiles/example");
          let example_parent = example.parent().ok_or_else(|| {
            format!("invalid example path: {}", example.display())
          })?;
          fs::create_dir_all(example_parent).map_err(|e| e.to_string())?;
          if !example.exists() {
            fs::write(&example, "Example Hjem standalone configuration.\n")
              .map_err(|e| e.to_string())?;
            created_files.push(example);
          }
          fs::write(
            &home_nix,
            format!(
              "{{\n  version = 3;\n  files = [\n    {{\n      type = \
               \"symlink\";\n      source = ./dotfiles/example;\n      target \
               = \"{}/.config/example\";\n    }}\n  ];\n}}\n",
              home_dir()?.display()
            ),
          )
          .map_err(|e| e.to_string())?;
          created_files.push(home_nix.clone());
        }

        if !no_flake {
          let flake_nix = conf_dir.join("flake.nix");
          if !flake_nix.exists() {
            let user =
              std::env::var("USER").unwrap_or_else(|_| "user".to_string());
            fs::write(
              &flake_nix,
              format!(
                "{{\n  description = \"Hjem standalone configuration\";\n\n  \
                 outputs = {{ self }}: {{\n    \
                 hjemConfigurations.\"{user}\".manifest = import \
                 ./hjem.nix;\n  }};\n}}\n"
              ),
            )
            .map_err(|e| e.to_string())?;
            created_files.push(flake_nix);
          }
        }

        println!(
          "Initialized Hjem standalone config in {}",
          conf_dir.display()
        );
        if created_files.is_empty() {
          println!("No new files were created (existing config kept as-is).");
        } else {
          for path in created_files {
            println!("Created {}", path.display());
          }
        }
        if no_flake {
          println!(
            "Next step: hjem standalone switch --config {}",
            home_nix.display()
          );
        } else {
          println!(
            "Next step: hjem standalone switch --flake {}",
            conf_dir.display()
          );
        }

        if switch {
          println!("Applying initial generation...");
          let source = if no_flake {
            StandaloneSource::Config(home_nix)
          } else {
            StandaloneSource::Flake(conf_dir)
          };
          standalone_switch_from_source(
            source,
            None,
            None,
            Vec::new(),
            ".backup-".to_string(),
            false,
          )?;
          println!("Initial generation applied.");
        }

        Ok(())
      },
      Self::Switch {
        manifest,
        config,
        flake,
        flake_attr,
        store_path,
        state_dir,
        rollback,
        external_linker,
        linker_args,
        prefix,
        impure,
      } => {
        if rollback {
          let set_count = usize::from(manifest.is_some())
            + usize::from(config.is_some())
            + usize::from(flake.is_some())
            + usize::from(flake_attr.is_some())
            + usize::from(store_path.is_some());
          if set_count != 0 {
            return Err(
              "--rollback cannot be combined with \
               --manifest/--config/--flake/--flake-attr/--store-path"
                .to_string(),
            );
          }
          standalone_switch_rollback(
            state_dir,
            external_linker,
            linker_args,
            prefix,
            impure,
          )?;
        } else {
          let source = StandaloneSource::from_args(
            manifest, config, flake, flake_attr, store_path,
          )?;
          standalone_switch_from_source(
            source,
            state_dir,
            external_linker,
            linker_args,
            prefix,
            impure,
          )?;
        }
        Ok(())
      },
      Self::Build {
        manifest,
        config,
        flake,
        flake_attr,
        state_dir,
        store_path,
        impure,
      } => {
        let manifest = StandaloneSource::from_args(
          manifest, config, flake, flake_attr, store_path,
        )?
        .resolve(impure)?;
        let _ = Manifest::load(&manifest.path, impure)?;
        let base = standalone_state_dir(state_dir)?;
        let builds = base.join("builds");
        fs::create_dir_all(&builds).map_err(|e| e.to_string())?;
        let build_id = now_id("build");
        atomic_copy(&manifest.path, &builds.join(format!("{build_id}.json")))?;
        println!("Build recorded: {build_id}");
        Ok(())
      },
      Self::Generations { state_dir } => {
        let base = standalone_state_dir(state_dir)?;
        let gens = list_generations(&base)?;
        if gens.is_empty() {
          println!(
            "No generations found in {}",
            base.join("generations").display()
          );
          return Ok(());
        }
        for g in gens {
          println!("{}", g.display());
        }
        Ok(())
      },
      Self::RemoveGenerations { ids, state_dir } => {
        if ids.is_empty() {
          return Err(
            "remove-generations expects at least one generation id".to_string(),
          );
        }
        let base = standalone_state_dir(state_dir)?;
        let current = read_current_generation_id(&base)?;
        let mut removed = 0usize;
        for id in ids {
          if current.as_deref() == Some(id.as_str()) {
            return Err(format!(
              "Refusing to remove current generation {id}; roll back first"
            ));
          }
          let path = base.join("generations").join(&id);
          if path.exists() {
            fs::remove_dir_all(&path).map_err(|e| e.to_string())?;
            removed += 1;
          }
        }
        println!("Removed {removed} generation(s).");
        Ok(())
      },
      Self::Rollback {
        state_dir,
        generation,
        external_linker,
        linker_args,
        prefix,
        impure,
      } => {
        let base = standalone_state_dir(state_dir)?;
        let target_id = if let Some(generation) = generation {
          generation
        } else {
          previous_generation_id(&base)?
        };
        let target = generation_manifest_path(&base, &target_id)?;
        let state = base.join("current").join("manifest.json");
        let verified = Manifest::load(&target, impure)?;
        ActivateArgs {
          manifest: target,
          state,
          update_state: true,
          actions_file: Some(base.join("current").join("actions.json")),
          prefix,
          impure,
          external_linker,
          linker_args,
          json: false,
        }
        .run(verified)?;
        set_current_package_profile(&base, &target_id)?;
        set_current_generation_id(&base, &target_id)?;
        println!("Rolled back to generation {target_id}");
        Ok(())
      },
      Self::ExpireGenerations {
        timestamp,
        keep_last,
        state_dir,
      } => {
        let base = standalone_state_dir(state_dir)?;
        let mut gens = list_generations(&base)?;
        if timestamp.is_none() && keep_last.is_none() {
          return Err(
            "expire-generations expects a timestamp and/or --keep-last N"
              .to_string(),
          );
        }
        let cutoff = timestamp
          .as_deref()
          .map(parse_expire_timestamp)
          .transpose()?;
        let current = read_current_generation_id(&base)?;
        let protected_by_keep_last = keep_last
          .map(|keep_last| newest_generation_ids(&gens, keep_last))
          .unwrap_or_default();
        let mut removed = 0usize;

        for path in gens.drain(..) {
          let Some(id) = generation_id_from_path(&path) else {
            continue;
          };
          if current.as_deref() == Some(id.as_str()) {
            continue;
          }
          if protected_by_keep_last.contains(&id) {
            continue;
          }
          let Some(gen_ts) = generation_timestamp_from_id(&id) else {
            continue;
          };
          if cutoff.is_none_or(|cutoff| gen_ts <= cutoff) {
            fs::remove_dir_all(path).map_err(|e| e.to_string())?;
            removed += 1;
          }
        }
        println!("Expired {removed} generation(s).");
        Ok(())
      },
    }
  }
}

struct ResolvedManifest {
  path:      PathBuf,
  packages:  Vec<PathBuf>,
  _temp_dir: Option<PathBuf>,
}

enum StandaloneSource {
  Manifest(PathBuf),
  Config(PathBuf),
  Flake(PathBuf),
  FlakeWithAttr(String, Option<String>),
  StorePath(PathBuf),
}

impl StandaloneSource {
  fn from_args(
    manifest: Option<PathBuf>,
    config: Option<PathBuf>,
    flake: Option<String>,
    flake_attr: Option<String>,
    store_path: Option<PathBuf>,
  ) -> Result<Self, String> {
    if flake_attr.is_some() && flake.is_none() {
      return Err("--flake-attr requires --flake".to_string());
    }

    match (manifest, config, flake, store_path) {
      (Some(path), None, None, None) => Ok(Self::Manifest(path)),
      (None, Some(path), None, None) => Ok(Self::Config(path)),
      (None, None, Some(flake), None) => {
        Ok(Self::FlakeWithAttr(flake, flake_attr))
      },
      (None, None, None, Some(path)) => Ok(Self::StorePath(path)),
      _ => {
        Err(
          "Provide exactly one of --manifest, --config, --flake or \
           --store-path for standalone commands"
            .to_string(),
        )
      },
    }
  }

  fn resolve(&self, impure: bool) -> Result<ResolvedManifest, String> {
    let mut validate_store_paths = false;

    let json = match self {
      Self::Manifest(path) => {
        return Ok(ResolvedManifest {
          path:      path.clone(),
          packages:  Vec::new(),
          _temp_dir: None,
        });
      },
      Self::Config(path) => eval_nix_config(path, impure)?,
      Self::Flake(path) => {
        let flake = path
          .to_str()
          .ok_or_else(|| "Invalid flake path".to_string())?;
        eval_nix_flake(flake, None, impure)?
      },
      Self::FlakeWithAttr(flake, attr) => {
        eval_nix_flake(flake, attr.as_deref(), impure)?
      },
      Self::StorePath(path) => {
        if !path.starts_with("/nix/store") {
          return Err("Path must be inside the nix store".to_string());
        }
        let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
        let json = serde_json::from_reader(file).map_err(|e| e.to_string())?;
        validate_store_paths = true;
        json
      },
    };

    let packages = extract_package_paths(&json, validate_store_paths)?;
    let manifest = extract_manifest_json(json)?;
    let temp_dir = mk_temp_dir("hjem-manifest-eval")?;
    let path = temp_dir.join("manifest.json");
    fs::write(
      &path,
      serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;

    Ok(ResolvedManifest {
      path,
      packages,
      _temp_dir: Some(temp_dir),
    })
  }
}

fn standalone_switch_from_source(
  source: StandaloneSource,
  state_dir: Option<PathBuf>,
  external_linker: Option<PathBuf>,
  linker_args: Vec<String>,
  prefix: String,
  impure: bool,
) -> Result<(), String> {
  info!("evaluating standalone input");
  let manifest = source.resolve(impure)?;

  let base = standalone_state_dir(state_dir)?;
  info!("applying manifest");
  let state = base.join("current").join("manifest.json");
  let actions_file = base.join("current").join("actions.json");
  let verified_manifest = Manifest::load(&manifest.path, impure)?;
  let store_paths = verified_manifest.store_paths();
  ActivateArgs {
    manifest: manifest.path.clone(),
    state,
    update_state: true,
    actions_file: Some(actions_file),
    prefix,
    impure,
    external_linker,
    linker_args,
    json: false,
  }
  .run(verified_manifest)?;

  let generation_id =
    record_generation(&base, &manifest.path, &store_paths, &manifest.packages)?;
  write_last_source(&base, &source)?;
  set_current_package_profile(&base, &generation_id)?;
  set_current_generation_id(&base, &generation_id)?;
  println!("Activated generation {generation_id}");
  Ok(())
}

fn standalone_switch_rollback(
  state_dir: Option<PathBuf>,
  external_linker: Option<PathBuf>,
  linker_args: Vec<String>,
  prefix: String,
  impure: bool,
) -> Result<(), String> {
  let base = standalone_state_dir(state_dir)?;
  let target_id = previous_generation_id(&base)?;
  println!("Rolling back to generation {target_id}...");
  let target_manifest = base
    .join("generations")
    .join(&target_id)
    .join("manifest.json");
  if !target_manifest.exists() {
    return Err(format!(
      "Generation manifest missing: {}",
      target_manifest.display()
    ));
  }

  let state = base.join("current").join("manifest.json");
  let verified = Manifest::load(&target_manifest, impure)?;
  ActivateArgs {
    manifest: target_manifest,
    state,
    update_state: true,
    actions_file: Some(base.join("current").join("actions.json")),
    prefix,
    impure,
    external_linker,
    linker_args,
    json: false,
  }
  .run(verified)?;
  set_current_package_profile(&base, &target_id)?;
  set_current_generation_id(&base, &target_id)?;
  Ok(())
}

// JSON alone loses the string context that tells Nix how to build store paths.
const NIX_EVAL_WITH_CONTEXT: &str = r#"
  value: {
    inherit value;
    context = builtins.getContext (builtins.toJSON value);
  }
"#;

#[derive(Deserialize)]
struct NixEvaluation {
  value:   Value,
  context: BTreeMap<String, NixStringContext>,
}

#[derive(Deserialize)]
struct NixStringContext {
  #[serde(default)]
  outputs:     Vec<String>,
  #[serde(default, rename = "allOutputs")]
  all_outputs: bool,
}

fn realize_nix_evaluation(bytes: &[u8]) -> Result<Value, String> {
  let evaluation: NixEvaluation = serde_json::from_slice(bytes)
    .map_err(|e| format!("nix eval output was not valid JSON: {e}"))?;
  if evaluation.context.is_empty() {
    return Ok(evaluation.value);
  }

  let mut cmd = ProcCommand::new("nix");
  cmd.args(["build", "--no-link"]);
  for (mut path, context) in evaluation.context {
    if context.all_outputs {
      path.push_str("^*");
    } else if !context.outputs.is_empty() {
      path.push('^');
      path.push_str(&context.outputs.join(","));
    }
    cmd.arg(path);
  }

  let output = cmd.output().map_err(|e| {
    format!("failed to execute 'nix build' for standalone dependencies: {e}")
  })?;
  if !output.status.success() {
    return Err(format!(
      "nix build failed for standalone dependencies: {}",
      String::from_utf8_lossy(&output.stderr)
    ));
  }
  Ok(evaluation.value)
}

fn eval_nix_config(config_path: &Path, impure: bool) -> Result<Value, String> {
  let mut cmd = ProcCommand::new("nix");
  cmd
    .args(["eval", "--json", "--apply", NIX_EVAL_WITH_CONTEXT, "--file"])
    .arg(config_path);
  if impure {
    cmd.arg("--impure");
  }
  let output = cmd.output().map_err(|e| {
    format!(
      "failed to execute 'nix eval' for config '{}': {e}. Ensure Nix is \
       installed and available in PATH",
      config_path.display()
    )
  })?;
  if !output.status.success() {
    return Err(format!(
      "nix eval failed for config '{}': {}\nHint: ensure the file evaluates \
       to a manifest value or {{ manifest = ...; }} and pass --impure if your \
       expression needs impure builtins",
      config_path.display(),
      String::from_utf8_lossy(&output.stderr)
    ));
  }
  realize_nix_evaluation(&output.stdout)
}

fn eval_nix_flake(
  flake_ref: &str,
  flake_attr: Option<&str>,
  impure: bool,
) -> Result<Value, String> {
  let user = std::env::var("USER").unwrap_or_else(|_| "default".to_string());
  let attr = flake_attr
    .map(str::to_string)
    .unwrap_or_else(|| format!("hjemConfigurations.\"{user}\""));
  let full_ref = format!("{flake_ref}#{attr}");
  let mut cmd = ProcCommand::new("nix");
  cmd
    .args(["eval", "--json", "--apply", NIX_EVAL_WITH_CONTEXT])
    .arg(full_ref);
  if impure {
    cmd.arg("--impure");
  }
  let output = cmd.output().map_err(|e| {
    format!(
      "failed to execute 'nix eval' for flake '{flake_ref}': {e}. Ensure Nix \
       is installed and available in PATH"
    )
  })?;
  if !output.status.success() {
    return Err(format!(
      "nix eval failed for flake '{}': {}\nHint: verify the flake output attr \
       '{}' exists and evaluates to a manifest",
      flake_ref,
      String::from_utf8_lossy(&output.stderr),
      attr
    ));
  }
  realize_nix_evaluation(&output.stdout)
}

fn extract_manifest_json(value: Value) -> Result<Value, String> {
  if value.get("version").is_some() && value.get("files").is_some() {
    return Ok(value);
  }
  if let Some(manifest) = value.get("manifest") {
    return Ok(manifest.clone());
  }
  Err(
    "evaluated Nix value is not a manifest.\nExpected either:\n  1) { version \
     = 3; files = [ ... ]; }\n  2) { manifest = { version = 3; files = [ ... \
     ]; }; }"
      .to_string(),
  )
}

fn extract_package_paths(
  value: &Value,
  validate: bool,
) -> Result<Vec<PathBuf>, String> {
  let Some(packages) = value.get("packages") else {
    return Ok(Vec::new());
  };

  let package_paths: Vec<PathBuf> = packages
    .as_array()
    .ok_or_else(|| "standalone packages must evaluate to a list".to_string())?
    .iter()
    .map(|package| {
      package.as_str().map(PathBuf::from).ok_or_else(|| {
        "standalone package entries must evaluate to store paths".to_string()
      })
    })
    .collect::<Result<_, _>>()?;

  if validate {
    for path in &package_paths {
      if !path.starts_with("/nix/store") || !path.exists() {
        return Err(format!(
          "standalone package entry '{}' does not evaluate to a real store \
           path",
          path.display()
        ));
      }
    }
  }
  Ok(package_paths)
}

fn mk_temp_dir(prefix: &str) -> Result<PathBuf, String> {
  let now = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_err(|e| e.to_string())?
    .as_nanos();
  let dir =
    std::env::temp_dir().join(format!("{prefix}-{}-{now}", std::process::id()));
  fs::create_dir_all(&dir).map_err(|e| {
    format!(
      "failed to create temporary directory '{}': {e}",
      dir.display()
    )
  })?;
  Ok(dir)
}

struct ActivateArgs {
  manifest:        PathBuf,
  state:           PathBuf,
  update_state:    bool,
  actions_file:    Option<PathBuf>,
  prefix:          String,
  impure:          bool,
  external_linker: Option<PathBuf>,
  linker_args:     Vec<String>,
  json:            bool,
}

impl ActivateArgs {
  fn run(self, new_manifest: Manifest) -> Result<(), String> {
    let had_state = self.state.exists();
    let manifest_changed =
      had_state && !new_manifest.equivalent_to(&self.state, self.impure)?;
    trace!(
      manifest.path = %self.manifest.display(),
      state.path = %self.state.display(),
      state.exists = had_state,
      manifest.changed = manifest_changed,
      "prepared activation"
    );

    let actions = if had_state {
      let old_manifest = Manifest::load(&self.state, self.impure)?;
      new_manifest.trigger_actions(&old_manifest)
    } else {
      Vec::new()
    };

    log_manifest_paths(&new_manifest);

    if let Some(linker) = self.external_linker {
      run_external_linker(
        &linker,
        &self.linker_args,
        &self.manifest,
        &self.state,
        manifest_changed,
      )?;
    } else {
      new_manifest
        .diff(&self.state, &self.prefix, true)
        .map_err(|e| format!("built-in linker activation failed: {e}"))?;
    }

    if self.update_state {
      atomic_copy(&self.manifest, &self.state)?;
    }

    let result = ActivateResult {
      mode: if had_state {
        "incremental".to_string()
      } else {
        "first".to_string()
      },
      actions,
    };

    if let Some(actions_file) = self.actions_file {
      if let Some(parent) = actions_file.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
      }
      fs::write(
        actions_file,
        serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?,
      )
      .map_err(|e| e.to_string())?;
    }

    if self.json {
      print_json(&result)?;
    } else {
      println!("mode={}", result.mode);
    }

    Ok(())
  }
}

fn run_external_linker(
  linker: &Path,
  linker_args: &[String],
  new_manifest: &Path,
  old_manifest: &Path,
  manifest_changed: bool,
) -> Result<(), String> {
  debug!(linker.path = %linker.display(), "using external linker");
  let mut cmd = ProcCommand::new(linker);
  for arg in linker_args {
    cmd.arg(arg);
  }

  if manifest_changed {
    cmd.arg("diff").arg(new_manifest).arg(old_manifest);
  } else {
    cmd.arg("activate").arg(new_manifest);
  }

  let status = cmd.status().map_err(|e| {
    format!(
      "failed to execute external linker '{}': {e}",
      linker.display()
    )
  })?;
  if status.success() {
    Ok(())
  } else {
    Err(format!(
      "external linker '{}' failed with status {}",
      linker.display(),
      status
    ))
  }
}

fn log_manifest_paths(manifest: &Manifest) {
  for file in &manifest.files {
    debug!(
      file.kind = %file.kind,
      file.target = %file.target.display(),
      "applying managed file"
    );
  }
}

struct ReloadActionsArgs {
  actions_file:            Option<PathBuf>,
  old_manifest:            Option<PathBuf>,
  new_manifest:            Option<PathBuf>,
  impure:                  bool,
  user:                    String,
  require_running_systemd: bool,
  json:                    bool,
}

impl ReloadActionsArgs {
  fn run(self) -> Result<(), String> {
    if self.require_running_systemd {
      let status = ProcCommand::new("systemctl")
        .args(["--user", "is-system-running"])
        .output()
        .map_err(|e| format!("failed to query systemd user status: {e}"))?;

      let running = String::from_utf8_lossy(&status.stdout).trim().to_string();
      if !(running == "running" || running == "degraded") {
        let res = ReloadResult {
          skipped: true,
          reason:  Some(format!(
            "User systemd for {} is not running (status: {running})",
            self.user
          )),
          applied: 0,
        };
        if self.json {
          print_json(&res)?;
        } else if let Some(reason) = res.reason {
          println!("{reason}");
        }
        return Ok(());
      }
    }

    let daemon_reload = ProcCommand::new("systemctl")
      .args(["--user", "daemon-reload"])
      .status()
      .map_err(|e| {
        format!("failed to run systemctl --user daemon-reload: {e}")
      })?;
    if !daemon_reload.success() {
      return Err("systemctl --user daemon-reload failed".to_string());
    }

    let actions =
      match (self.actions_file, self.old_manifest, self.new_manifest) {
        (Some(actions_file), None, None) => {
          if !actions_file.exists() {
            let res = ReloadResult {
              skipped: true,
              reason:  Some(format!(
                "No activation metadata for {}; skipping.",
                self.user
              )),
              applied: 0,
            };
            if self.json {
              print_json(&res)?;
            }
            return Ok(());
          }

          let parsed: ActivateResult = serde_json::from_slice(
            &fs::read(&actions_file).map_err(|e| e.to_string())?,
          )
          .map_err(|e| {
            format!(
              "failed to parse actions file '{}': {e}",
              actions_file.display()
            )
          })?;

          parsed.actions
        },
        (None, Some(old_manifest), Some(new_manifest)) => {
          if !old_manifest.exists() {
            let res = ReloadResult {
              skipped: true,
              reason:  Some(format!(
                "No previous manifest for {}; skipping trigger-based restarts.",
                self.user
              )),
              applied: 0,
            };
            if self.json {
              print_json(&res)?;
            }
            return Ok(());
          }

          let old_manifest = Manifest::load(&old_manifest, self.impure)?;
          Manifest::load(&new_manifest, self.impure)?
            .trigger_actions(&old_manifest)
        },
        _ => {
          return Err(
            "provide either --actions-file or both --old-manifest and \
             --new-manifest"
              .to_string(),
          );
        },
      };

    let mut applied = 0usize;
    for action in actions {
      let mut cmd = ProcCommand::new("systemctl");
      cmd.arg("--user");
      match action.action.as_str() {
        "restart" => {
          cmd.arg("try-restart").arg(&action.unit);
        },
        "reload" => {
          cmd.arg("reload-or-try-restart").arg(&action.unit);
        },
        _ => {
          continue;
        },
      }

      let status = cmd.status().map_err(|e| e.to_string())?;
      if !status.success() {
        warn!(
          action.kind = %action.action,
          systemd.unit = %action.unit,
          "systemd action failed"
        );
      }
      applied += 1;
    }

    if self.json {
      print_json(&ReloadResult {
        skipped: false,
        reason: None,
        applied,
      })?;
    }

    Ok(())
  }
}

fn run_update_state(
  manifest: &Path,
  state: &Path,
  json: bool,
) -> Result<(), String> {
  let state_manifest = Manifest::load(manifest, false)?;
  let mut store_paths = state_manifest.store_paths();
  atomic_copy(manifest, state)?;
  store_paths.extend(linked_store_paths(&state_manifest));
  install_state_gc_roots(state, &store_paths)?;

  if json {
    print_json(&serde_json::json!({ "updated": true }))?;
  }

  Ok(())
}

fn run_cleanup_state(
  state_dir: &Path,
  enabled_users: &[String],
  json: bool,
) -> Result<(), String> {
  fs::create_dir_all(state_dir).map_err(|e| e.to_string())?;

  let enabled: BTreeSet<&str> =
    enabled_users.iter().map(String::as_str).collect();
  let mut removed = Vec::new();

  for entry in fs::read_dir(state_dir).map_err(|e| e.to_string())? {
    let entry = entry.map_err(|e| e.to_string())?;
    let file_name = entry.file_name();
    let file_name = file_name.to_string_lossy();

    let user = file_name
      .strip_prefix("manifest-")
      .and_then(|s| s.strip_suffix(".json"))
      .or_else(|| {
        file_name
          .strip_prefix("actions-")
          .and_then(|s| s.strip_suffix(".json"))
      });

    if let Some(user) = user
      && !enabled.contains(user)
    {
      fs::remove_file(entry.path()).map_err(|e| e.to_string())?;
      let roots = state_gc_roots_dir(state_dir, user);
      if roots.exists() {
        fs::remove_dir_all(roots).map_err(|e| e.to_string())?;
      }
      removed.push(file_name.to_string());
    }
  }

  if json {
    print_json(&CleanupResult { removed })?;
  }

  Ok(())
}

trait ManifestExt: Sized {
  fn load(path: &Path, impure: bool) -> Result<Self, String>;
  fn equivalent_to(&self, path: &Path, impure: bool) -> Result<bool, String>;
  fn store_paths(&self) -> BTreeSet<PathBuf>;
  fn trigger_actions(&self, previous: &Self) -> Vec<TriggerAction>;
}

fn linked_store_paths(manifest: &Manifest) -> BTreeSet<PathBuf> {
  manifest
    .files
    .iter()
    .filter(|file| file.kind == FileKind::Symlink)
    .filter_map(|file| fs::read_link(&file.target).ok())
    .filter_map(|target| nix_store_path(&target))
    .collect()
}

fn file_sort_key(a: &File, b: &File) -> std::cmp::Ordering {
  a.target
    .cmp(&b.target)
    .then_with(|| a.kind.to_string().cmp(&b.kind.to_string()))
    .then_with(|| a.source.cmp(&b.source))
}

impl ManifestExt for Manifest {
  fn load(path: &Path, impure: bool) -> Result<Self, String> {
    let manifest = Self::read(path, impure).map_err(|e| {
      format!("failed to read manifest '{}': {e}", path.display())
    })?;
    let violations = manifest.verify();
    if violations.is_empty() {
      return Ok(manifest);
    }

    let errors = violations
      .iter()
      .map(std::string::ToString::to_string)
      .collect::<Vec<_>>()
      .join("\n");
    Err(format!(
      "manifest '{}' failed validation:\n{errors}",
      path.display()
    ))
  }

  fn equivalent_to(&self, path: &Path, impure: bool) -> Result<bool, String> {
    if !path.exists() {
      return Ok(false);
    }

    let previous = Self::load(path, impure)?;
    let mut previous_files = previous.files.iter().collect::<Vec<_>>();
    let mut current_files = self.files.iter().collect::<Vec<_>>();
    previous_files.sort_by(|a, b| file_sort_key(a, b));
    current_files.sort_by(|a, b| file_sort_key(a, b));
    Ok(previous_files == current_files)
  }

  fn store_paths(&self) -> BTreeSet<PathBuf> {
    self
      .files
      .iter()
      .filter_map(|file| file.source.as_deref())
      .filter_map(nix_store_path)
      .collect()
  }

  fn trigger_actions(&self, previous: &Self) -> Vec<TriggerAction> {
    let old_units = unit_sources(previous);
    let new_units = unit_sources(self);
    let mut actions = Vec::new();

    for (unit, new_source) in &new_units {
      let Some(old_source) = old_units.get(unit) else {
        continue;
      };

      let new = unit_triggers(new_source);
      let restart = new.restart.as_deref().unwrap_or_default();
      let reload = new.reload.as_deref().unwrap_or_default();
      if restart.is_empty() && reload.is_empty() {
        continue;
      }
      let old = unit_triggers(old_source);
      let (action, reason) =
        if !restart.is_empty() && Some(restart) != old.restart.as_deref() {
          ("restart", "restart trigger changed")
        } else if !reload.is_empty() && Some(reload) != old.reload.as_deref() {
          ("reload", "reload trigger changed")
        } else {
          continue;
        };
      actions.push(TriggerAction {
        action: action.to_string(),
        unit:   unit.to_string(),
        reason: reason.to_string(),
      });
    }

    actions
  }
}

// The main unit sorts before the drop-ins, which apply in filename order.
type UnitSources<'a> = BTreeMap<Option<&'a str>, &'a Path>;

fn unit_sources(manifest: &Manifest) -> BTreeMap<&str, UnitSources<'_>> {
  let mut sources = BTreeMap::<_, UnitSources<'_>>::new();

  for file in &manifest.files {
    if file.kind != FileKind::Symlink {
      continue;
    }
    let Some(source) = &file.source else {
      continue;
    };
    let (Some(parent), Some(name)) = (
      file.target.parent(),
      file.target.file_name().and_then(|name| name.to_str()),
    ) else {
      continue;
    };

    let (unit, drop_in) = if parent.ends_with("systemd/user") {
      // Aliases point back into the same home unit directory.
      if file.follow_symlinks == Some(false) && source.parent() == Some(parent)
      {
        continue;
      }
      (name, None)
    } else if name.ends_with(".conf")
      && parent
        .parent()
        .is_some_and(|dir| dir.ends_with("systemd/user"))
      && let Some(unit) = parent
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".d"))
    {
      (unit, Some(name))
    } else {
      continue;
    };
    if !matches!(
      unit.rsplit_once('.'),
      Some((_, "service" | "socket" | "timer"))
    ) {
      continue;
    }

    sources.entry(unit).or_default().insert(drop_in, source);
  }

  sources
}

#[derive(Default)]
struct UnitTriggers {
  restart: Option<String>,
  reload:  Option<String>,
}

fn unit_triggers(sources: &UnitSources<'_>) -> UnitTriggers {
  let mut triggers = UnitTriggers::default();
  let mut line = String::new();
  // An explicit empty value still wins over a lower-priority assignment.
  for source in sources.values().rev() {
    let Ok(file) = fs::File::open(source) else {
      continue;
    };
    let mut reader = BufReader::new(file);
    loop {
      line.clear();
      match reader.read_line(&mut line) {
        Ok(0) | Err(_) => break,
        Ok(_) => (),
      }
      let entry = line.trim_end_matches(['\r', '\n']);
      if triggers.restart.is_none()
        && let Some(value) = entry.strip_prefix("X-Restart-Triggers=")
      {
        triggers.restart = Some(value.to_string());
      } else if triggers.reload.is_none()
        && let Some(value) = entry.strip_prefix("X-Reload-Triggers=")
      {
        triggers.reload = Some(value.to_string());
      }
      if triggers.restart.is_some() && triggers.reload.is_some() {
        return triggers;
      }
    }
  }
  triggers
}

fn atomic_copy(src: &Path, dst: &Path) -> Result<(), String> {
  let parent = dst
    .parent()
    .ok_or_else(|| format!("state path has no parent: {}", dst.display()))?;
  fs::create_dir_all(parent).map_err(|e| e.to_string())?;

  let tmp = parent.join(format!(".hjem-manifest-{}.tmp", std::process::id()));
  fs::copy(src, &tmp).map_err(|e| {
    format!(
      "failed to copy '{}' to '{}': {e}",
      src.display(),
      tmp.display()
    )
  })?;
  fs::rename(&tmp, dst).map_err(|e| {
    format!(
      "failed to replace state manifest '{}' with '{}': {e}",
      dst.display(),
      src.display()
    )
  })?;

  Ok(())
}

fn print_json<T: Serialize>(value: &T) -> Result<(), String> {
  let output =
    serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
  println!("{output}");
  Ok(())
}

fn standalone_state_dir(
  override_dir: Option<PathBuf>,
) -> Result<PathBuf, String> {
  if let Some(path) = override_dir {
    return Ok(path);
  }

  if let Ok(xdg) = std::env::var("XDG_STATE_HOME") {
    return Ok(PathBuf::from(xdg).join("hjem").join("standalone"));
  }

  let home =
    std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
  Ok(
    PathBuf::from(home)
      .join(".local")
      .join("state")
      .join("hjem")
      .join("standalone"),
  )
}

fn record_generation(
  base: &Path,
  manifest_path: &Path,
  store_paths: &BTreeSet<PathBuf>,
  packages: &[PathBuf],
) -> Result<String, String> {
  let generation_id = now_id("generation");
  let generation_dir = base.join("generations").join(&generation_id);
  fs::create_dir_all(&generation_dir).map_err(|e| e.to_string())?;
  atomic_copy(manifest_path, &generation_dir.join("manifest.json"))?;
  install_generation_gc_roots(&generation_dir, store_paths)?;
  write_generation_packages(&generation_dir, packages)?;
  install_package_profile(&generation_dir, packages)?;
  Ok(generation_id)
}

fn install_generation_gc_roots(
  generation_dir: &Path,
  store_paths: &BTreeSet<PathBuf>,
) -> Result<(), String> {
  if store_paths.is_empty() {
    return Ok(());
  }

  let roots = generation_dir.join("gc-roots");
  fs::create_dir_all(&roots).map_err(|e| e.to_string())?;
  for (index, store_path) in store_paths.iter().enumerate() {
    let root = roots.join(index.to_string());
    let output = ProcCommand::new("nix-store")
      .arg("--add-root")
      .arg(&root)
      .arg("--indirect")
      .arg("--realise")
      .arg(store_path)
      .output()
      .map_err(|e| {
        format!(
          "failed to create GC root for '{}': {e}",
          store_path.display()
        )
      })?;
    if !output.status.success() {
      return Err(format!(
        "failed to create GC root for '{}': {}",
        store_path.display(),
        String::from_utf8_lossy(&output.stderr)
      ));
    }
  }
  Ok(())
}

fn state_gc_roots_dir(state_dir: &Path, user: &str) -> PathBuf {
  state_dir.join(format!("gc-roots-{user}"))
}

fn install_state_gc_roots(
  state: &Path,
  store_paths: &BTreeSet<PathBuf>,
) -> Result<(), String> {
  let state_dir = state
    .parent()
    .ok_or_else(|| format!("state path has no parent: {}", state.display()))?;
  let user = state
    .file_name()
    .and_then(|name| name.to_str())
    .and_then(|name| name.strip_prefix("manifest-"))
    .and_then(|name| name.strip_suffix(".json"))
    .ok_or_else(|| {
      format!("state path is not a per-user manifest: {}", state.display())
    })?;
  let roots = state_gc_roots_dir(state_dir, user);

  if store_paths.is_empty() {
    if roots.exists() {
      fs::remove_dir_all(roots).map_err(|e| e.to_string())?;
    }
    return Ok(());
  }

  match ProcCommand::new("nix-store").arg("--version").output() {
    Ok(output) if output.status.success() => {},
    Ok(output) => {
      return Err(format!(
        "failed to check nix-store while creating state GC roots: {}",
        String::from_utf8_lossy(&output.stderr)
      ));
    },
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
      warn!(
        state.path = %state.display(),
        "nix-store is unavailable; skipping state GC roots"
      );
      return Ok(());
    },
    Err(error) => {
      return Err(format!(
        "failed to execute nix-store while creating state GC roots: {error}"
      ));
    },
  }

  let generation = roots.join(now_id("generation"));
  install_generation_gc_roots(&generation, store_paths)?;

  for entry in fs::read_dir(&roots).map_err(|e| e.to_string())? {
    let entry = entry.map_err(|e| e.to_string())?;
    if entry.path() != generation {
      fs::remove_dir_all(entry.path()).map_err(|e| e.to_string())?;
    }
  }

  Ok(())
}

fn nix_store_path(path: &Path) -> Option<PathBuf> {
  let relative = path.strip_prefix("/nix/store").ok()?;
  let name = relative.components().next()?;
  Some(Path::new("/nix/store").join(name))
}

fn write_generation_packages(
  generation_dir: &Path,
  packages: &[PathBuf],
) -> Result<(), String> {
  if packages.is_empty() {
    return Ok(());
  }

  let packages = packages
    .iter()
    .map(|path| path.display().to_string())
    .collect::<Vec<_>>();
  fs::write(
    generation_dir.join("packages.json"),
    serde_json::to_vec_pretty(&packages).map_err(|e| e.to_string())?,
  )
  .map_err(|e| e.to_string())
}

fn read_generation_packages(
  generation_dir: &Path,
) -> Result<Vec<PathBuf>, String> {
  let path = generation_dir.join("packages.json");
  if !path.exists() {
    return Ok(Vec::new());
  }

  let bytes = fs::read(&path).map_err(|e| e.to_string())?;
  let packages =
    serde_json::from_slice::<Vec<String>>(&bytes).map_err(|e| {
      format!(
        "failed to read generation packages '{}': {e}",
        path.display()
      )
    })?;
  Ok(packages.into_iter().map(PathBuf::from).collect())
}

fn install_package_profile(
  generation_dir: &Path,
  packages: &[PathBuf],
) -> Result<(), String> {
  if packages.is_empty() {
    return Ok(());
  }

  let profile = generation_dir.join("profile");
  let mut cmd = ProcCommand::new("nix");
  cmd
    .arg("profile")
    .arg("install")
    .arg("--profile")
    .arg(&profile);
  for package in packages {
    cmd.arg(package);
  }

  let output = cmd.output().map_err(|e| {
    format!(
      "failed to execute 'nix profile install' for standalone packages: {e}. \
       Ensure Nix is installed and available in PATH"
    )
  })?;
  if output.status.success() {
    Ok(())
  } else {
    Err(format!(
      "nix profile install failed for standalone packages: {}",
      String::from_utf8_lossy(&output.stderr)
    ))
  }
}

fn set_current_package_profile(
  base: &Path,
  generation: &str,
) -> Result<(), String> {
  let generation_dir = base.join("generations").join(generation);
  let generation_profile = generation_dir.join("profile");
  let current_profile = base.join("current-profile");

  let packages = read_generation_packages(&generation_dir)?;
  if packages.is_empty() {
    if current_profile.exists() || current_profile.is_symlink() {
      fs::remove_file(&current_profile).map_err(|e| e.to_string())?;
    }
    return Ok(());
  }

  if fs::symlink_metadata(&generation_profile).is_err() {
    install_package_profile(&generation_dir, &packages)?;
  }

  let tmp = base.join(format!(".current-profile-{}", std::process::id()));
  if tmp.exists() || tmp.is_symlink() {
    fs::remove_file(&tmp).map_err(|e| e.to_string())?;
  }
  std::os::unix::fs::symlink(&generation_profile, &tmp)
    .map_err(|e| e.to_string())?;
  fs::rename(&tmp, &current_profile).map_err(|e| e.to_string())
}

fn list_generations(base: &Path) -> Result<Vec<PathBuf>, String> {
  let generations_dir = base.join("generations");
  if !generations_dir.exists() {
    return Ok(Vec::new());
  }

  let mut out = Vec::new();
  for entry in fs::read_dir(&generations_dir).map_err(|e| e.to_string())? {
    let entry = entry.map_err(|e| e.to_string())?;
    if entry.path().is_dir() {
      out.push(entry.path());
    }
  }
  out.sort();
  Ok(out)
}

fn generation_manifest_path(
  base: &Path,
  generation: &str,
) -> Result<PathBuf, String> {
  if generation_order_key(generation).is_none() {
    return Err(format!("invalid generation id: {generation}"));
  }

  let manifest = base
    .join("generations")
    .join(generation)
    .join("manifest.json");
  if !manifest.exists() {
    return Err(format!(
      "Generation manifest missing: {}",
      manifest.display()
    ));
  }
  Ok(manifest)
}

fn generation_id_from_path(path: &Path) -> Option<String> {
  path.file_name().map(|x| x.to_string_lossy().to_string())
}

fn generation_timestamp_from_id(id: &str) -> Option<u64> {
  generation_order_key(id).map(|(ts, _)| ts)
}

fn generation_order_key(id: &str) -> Option<(u64, u32)> {
  let mut parts = id.split('-');
  let (Some("generation"), Some(seconds), Some(nanoseconds), None) =
    (parts.next(), parts.next(), parts.next(), parts.next())
  else {
    return None;
  };
  let ts = seconds.parse::<u64>().ok()?;
  let nanos = nanoseconds.parse::<u32>().ok()?;
  Some((ts, nanos))
}

fn parse_expire_timestamp(input: &str) -> Result<u64, String> {
  let trimmed = input.trim();

  if let Ok(unix) = trimmed.parse::<u64>() {
    return Ok(unix);
  }

  if let Some(days_str) = trimmed
    .strip_prefix('-')
    .and_then(|s| s.strip_suffix(" days").or_else(|| s.strip_suffix('d')))
  {
    let days = days_str
      .trim()
      .parse::<u64>()
      .map_err(|_| format!("Invalid relative day count: {input}"))?;
    let now = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_err(|e| e.to_string())?
      .as_secs();
    return Ok(now.saturating_sub(days.saturating_mul(24 * 60 * 60)));
  }

  if let Ok(timestamp) = trimmed.parse::<Timestamp>() {
    return timestamp_to_seconds(timestamp.as_second(), input);
  }

  if let Ok(date) = Date::strptime("%F", trimmed) {
    return timestamp_to_seconds(
      date
        .to_zoned_datetime(TimeZone::UTC)
        .map_err(|error| format!("Invalid date: {input}: {error}"))?
        .timestamp()
        .as_second(),
      input,
    );
  }

  Err(format!(
    "Unsupported timestamp format '{input}'. Use unix seconds, YYYY-MM-DD, \
     RFC3339, or -N days"
  ))
}

fn timestamp_to_seconds(timestamp: i64, input: &str) -> Result<u64, String> {
  u64::try_from(timestamp)
    .map_err(|_| format!("Timestamp is before epoch: {input}"))
}

fn read_current_generation_id(base: &Path) -> Result<Option<String>, String> {
  let file = base.join("current-generation");
  if !file.exists() {
    return Ok(None);
  }
  let content = fs::read_to_string(file).map_err(|e| e.to_string())?;
  let id = content.trim().to_string();
  if id.is_empty() {
    Ok(None)
  } else {
    Ok(Some(id))
  }
}

fn set_current_generation_id(base: &Path, id: &str) -> Result<(), String> {
  fs::create_dir_all(base).map_err(|e| e.to_string())?;
  let current = base.join("current-generation");
  let current_tmp =
    base.join(format!(".current-generation-{}", std::process::id()));
  fs::write(&current_tmp, format!("{id}\n")).map_err(|e| e.to_string())?;
  fs::rename(&current_tmp, &current).map_err(|e| e.to_string())?;
  Ok(())
}

fn previous_generation_id(base: &Path) -> Result<String, String> {
  let mut ids = list_generations(base)?
    .into_iter()
    .filter_map(|p| generation_id_from_path(&p))
    .collect::<Vec<_>>();
  sort_generation_ids(&mut ids);
  if ids.len() < 2 {
    return Err("No previous generation available for rollback".to_string());
  }

  if let Some(current) = read_current_generation_id(base)?
    && let Some(idx) = ids.iter().position(|id| id == &current)
  {
    if idx == 0 {
      return Err("No previous generation available for rollback".to_string());
    }
    return Ok(ids[idx - 1].clone());
  }

  Ok(ids[ids.len() - 2].clone())
}

fn newest_generation_ids(
  generations: &[PathBuf],
  keep_last: usize,
) -> BTreeSet<String> {
  let mut ids = generations
    .iter()
    .filter_map(|path| generation_id_from_path(path))
    .collect::<Vec<_>>();
  sort_generation_ids(&mut ids);
  ids.into_iter().rev().take(keep_last).collect()
}

fn sort_generation_ids(ids: &mut [String]) {
  ids.sort_by(|a, b| {
    match (generation_order_key(a), generation_order_key(b)) {
      (Some(a_key), Some(b_key)) => a_key.cmp(&b_key).then_with(|| a.cmp(b)),
      _ => a.cmp(b),
    }
  });
}

fn write_last_source(
  base: &Path,
  source: &StandaloneSource,
) -> Result<(), String> {
  fs::create_dir_all(base).map_err(|e| e.to_string())?;
  let path = base.join("last-source");
  let content = match source {
    StandaloneSource::Manifest(path) => {
      format!("manifest={}\n", path.display())
    },
    StandaloneSource::Config(path) => format!("config={}\n", path.display()),
    StandaloneSource::Flake(path) => format!("flake={}\n", path.display()),
    StandaloneSource::FlakeWithAttr(flake, attr) => {
      let attr = attr.as_deref().unwrap_or_default();
      format!("flake={flake}\nflakeAttr={attr}\n")
    },
    StandaloneSource::StorePath(path) => {
      format!("storePath={}\n", path.display())
    },
  };
  fs::write(path, content).map_err(|e| e.to_string())
}

fn standalone_config_dir(dir: Option<PathBuf>) -> Result<PathBuf, String> {
  if let Some(dir) = dir {
    return Ok(dir);
  }
  if let Ok(config_home) = std::env::var("XDG_CONFIG_HOME") {
    return Ok(PathBuf::from(config_home).join("hjem"));
  }
  Ok(home_dir()?.join(".config").join("hjem"))
}

fn home_dir() -> Result<PathBuf, String> {
  std::env::home_dir()
    .ok_or_else(|| "could not determine home directory".to_string())
}

fn now_id(prefix: &str) -> String {
  let duration = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .unwrap_or_default();
  format!(
    "{prefix}-{}-{}",
    duration.as_secs(),
    duration.subsec_nanos()
  )
}

#[cfg(test)]
mod tests {
  use std::{
    fs,
    os::unix::fs::symlink,
    path::Path,
  };

  use super::{
    ActivateArgs,
    Command,
    Manifest,
    ManifestExt,
    StandaloneCommand,
    StandaloneSource,
    Verbosity,
    generation_manifest_path,
    generation_order_key,
    now_id,
    parse_expire_timestamp,
    parse_multicall_args,
  };

  #[test]
  fn built_in_linker_repairs_dangling_symlinks_on_unchanged_manifest() {
    let root = std::env::temp_dir().join(now_id("hjem-core-linker-test"));
    fs::create_dir_all(&root).expect("test directory should be created");

    let source = root.join("source");
    let target = root.join("target");
    let manifest = root.join("manifest.json");
    let state = root.join("state.json");
    fs::write(&source, "managed content").expect("source should be written");
    fs::write(
      &manifest,
      serde_json::json!({
        "version": 3,
        "files": [{
          "type": "symlink",
          "source": source,
          "target": target,
        }],
      })
      .to_string(),
    )
    .expect("manifest should be written");

    let activate = || {
      ActivateArgs {
        manifest:        manifest.clone(),
        state:           state.clone(),
        update_state:    true,
        actions_file:    None,
        prefix:          ".backup-".to_owned(),
        impure:          false,
        external_linker: None,
        linker_args:     Vec::new(),
        json:            false,
      }
    };

    activate()
      .run(Manifest::load(&manifest, false).expect("manifest should load"))
      .expect("initial activation should succeed");
    fs::remove_file(&target).expect("managed link should be removed");
    symlink(root.join("missing"), &target)
      .expect("dangling link should be created");

    activate()
      .run(Manifest::load(&manifest, false).expect("manifest should load"))
      .expect("unchanged manifest should repair dangling link");
    assert_eq!(
      fs::read_to_string(&target).expect("repaired link should be readable"),
      "managed content"
    );

    fs::remove_dir_all(root).expect("test directory should be removed");
  }

  #[test]
  fn generation_paths_reject_invalid_ids() {
    assert!(
      generation_manifest_path(Path::new("/state"), "../../outside").is_err()
    );
    assert!(
      generation_manifest_path(Path::new("/state"), "generation-1-2-extra")
        .is_err()
    );
    assert_eq!(generation_order_key("generation-1-2"), Some((1, 2)));
  }

  #[test]
  fn flake_attr_requires_a_flake_source() {
    assert!(
      StandaloneSource::from_args(
        None,
        Some("hjem.nix".into()),
        None,
        Some("hjemConfigurations.alice.manifest".to_string()),
        None,
      )
      .is_err()
    );
  }

  #[test]
  fn multicall_accepts_relative_expiry_timestamps() {
    let cli = parse_multicall_args(
      ["hjem-standalone", "expire-generations", "-30 days"].map(str::to_owned),
    )
    .expect("relative expiry timestamp should parse");
    let Command::Standalone {
      command:
        StandaloneCommand::ExpireGenerations {
          timestamp: Some(timestamp),
          ..
        },
    } = cli.command
    else {
      panic!("expected expire-generations command");
    };
    assert_eq!(timestamp, "-30 days");
  }

  #[test]
  fn verbosity_supports_explicit_and_repeated_short_flags() {
    let cli = parse_multicall_args(
      [
        "hjem",
        "manifest",
        "validate",
        "--manifest",
        "manifest.json",
      ]
      .map(str::to_owned),
    )
    .expect("default verbosity should parse");
    assert_eq!(cli.verbosity, "warn");

    let cli = parse_multicall_args(
      [
        "hjem",
        "--verbosity=trace",
        "manifest",
        "validate",
        "--manifest",
        "manifest.json",
      ]
      .map(str::to_owned),
    )
    .expect("explicit trace verbosity should parse");
    assert_eq!(Verbosity::parse(&cli.verbosity), Ok(Verbosity::Trace));

    let cli = parse_multicall_args(
      [
        "hjem",
        "manifest",
        "validate",
        "--manifest",
        "manifest.json",
        "-vv",
      ]
      .map(str::to_owned),
    )
    .expect("-vv should parse");
    assert_eq!(Verbosity::parse(&cli.verbosity), Ok(Verbosity::Debug));

    let cli = parse_multicall_args(
      [
        "hjem",
        "-vvvv",
        "manifest",
        "validate",
        "--manifest",
        "manifest.json",
      ]
      .map(str::to_owned),
    )
    .expect("-vvvv should parse");
    assert_eq!(Verbosity::parse(&cli.verbosity), Ok(Verbosity::Trace));
  }

  #[test]
  fn expiry_timestamps_accept_rfc3339_and_dates() {
    assert_eq!(parse_expire_timestamp("1970-01-01T00:00:01Z"), Ok(1));
    assert_eq!(parse_expire_timestamp("2024-01-02"), Ok(1_704_153_600));
  }
}
