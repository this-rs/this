//! Check packaging requirements locally and list dependencies before their consumers.
use serde::{Deserialize, de::IgnoredAny};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::{self, Write};
use std::process::{Command, ExitCode};

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_members: HashSet<String>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    publish: Option<Vec<IgnoredAny>>,
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    path: Option<IgnoredAny>,
    req: String,
    kind: Option<String>,
}

fn check(
    metadata: &Metadata,
    order_only: bool,
    mut out: impl Write,
    mut err: impl Write,
) -> io::Result<ExitCode> {
    let members: BTreeMap<_, _> = metadata
        .packages
        .iter()
        .filter(|p| metadata.workspace_members.contains(&p.id))
        .map(|p| (p.name.as_str(), p))
        .collect();
    if !order_only {
        // Sort only violations, not every dependency on the normal success path.
        let mut violations = Vec::new();
        for (name, p) in &members {
            if p.publish.as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            for d in &p.dependencies {
                if d.path.is_some() && matches!(d.req.as_str(), "" | "*") {
                    violations.push((name, &d.name, d.kind.as_deref().unwrap_or("normal")));
                }
            }
        }
        if !violations.is_empty() {
            violations.sort_unstable();
            writeln!(
                err,
                "DÉPENDANCES `path` SANS `version` DANS UN PAQUET PUBLIABLE :"
            )?;
            for (name, dep, kind) in violations {
                writeln!(err, "  {name} -> {dep}  [{kind}]")?;
            }
            writeln!(
                err,
                "\n`cargo package` refuse ces manifestes. Ajouter `version = \"…\"` (le `path` reste, il gagne en développement)."
            )?;
            return Ok(ExitCode::FAILURE);
        }
        writeln!(
            out,
            "OK : aucune dépendance `path` sans version dans les paquets publiables."
        )?;
        writeln!(out, "Ordre de publication calculé (voir --ordre) :")?;
    }
    // Iterative postorder. Mark on entry to handle development dependency cycles
    // and shared subgraphs. Include private prerequisites in the displayed order.
    let mut seen = HashSet::with_capacity(members.len());
    let mut stack = Vec::new();
    let mut line = 0;
    for &root in members.keys() {
        stack.push((root, false));
        while let Some((name, returning)) = stack.pop() {
            if returning {
                line += 1;
                writeln!(out, "{line:2}. {name}")?;
            } else if seen.insert(name) {
                stack.push((name, true));
                let deps: BTreeSet<_> = members[name]
                    .dependencies
                    .iter()
                    .map(|d| d.name.as_str())
                    .filter(|n| members.contains_key(n))
                    .collect();
                stack.extend(deps.into_iter().rev().map(|d| (d, false)));
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn main() -> io::Result<ExitCode> {
    let mut args = std::env::args().skip(1);
    let order_only = match (args.next().as_deref(), args.next()) {
        (None, None) => false,
        (Some("--ordre"), None) => true,
        (Some("--help" | "-h"), None) => {
            println!(
                "verifier-publication [--ordre]\nVérifie les manifestes Cargo du workspace courant. --ordre affiche seulement les paquets dans l’ordre de publication."
            );
            return Ok(ExitCode::SUCCESS);
        }
        _ => {
            eprintln!("Usage : verifier-publication [--ordre]");
            return Ok(ExitCode::from(2));
        }
    };
    let output = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
        .args([
            "metadata",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()?;
    if !output.status.success() {
        io::stderr().write_all(&output.stderr)?;
        return Ok(ExitCode::FAILURE);
    }
    let metadata = serde_json::from_slice(&output.stdout)?;
    check(
        &metadata,
        order_only,
        io::stdout().lock(),
        io::stderr().lock(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(packages: serde_json::Value, only: bool) -> (ExitCode, String, String) {
        let input = json!({"workspace_members":["a","b","c","d"],"packages":packages});
        let m: Metadata = serde_json::from_slice(&serde_json::to_vec(&input).unwrap()).unwrap();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let status = check(&m, only, &mut out, &mut err).unwrap();
        (
            status,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn path_versions_are_required_for_all_kinds_in_public_packages() {
        let packages = json!([
            {"id":"a","name":"a","publish":null,"dependencies":[
                {"name":"y","path":"/y","req":"","kind":"dev"},
                {"name":"x","path":"/x","req":"*","kind":null}]},
            {"id":"b","name":"b","publish":["private"],"dependencies":[
                {"name":"z","path":"/z","req":"*","kind":"build"}]},
            {"id":"c","name":"c","publish":[],"dependencies":[{"name":"private","path":"/x","req":"*"}]},
            {"id":"other","name":"other","dependencies":[{"name":"other","path":"/x","req":"*"}]}
        ]);
        let (status, out, err) = run(packages.clone(), false);
        assert_eq!(status, ExitCode::FAILURE);
        assert!(out.is_empty());
        assert_eq!(
            err.lines()
                .filter(|s| s.contains(" -> "))
                .collect::<Vec<_>>(),
            ["  a -> x  [normal]", "  a -> y  [dev]", "  b -> z  [build]"]
        );
        assert_eq!(
            run(packages, true),
            (
                ExitCode::SUCCESS,
                " 1. a\n 2. b\n 3. c\n".into(),
                String::new()
            )
        );
    }

    #[test]
    fn stable_with_diamonds_repeated_edges_and_private_prerequisites() {
        let (status, out, err) = run(
            json!([
                {"id":"d","name":"d","publish":[],"dependencies":[]},
                {"id":"a","name":"a","dependencies":[
                    {"name":"c","req":"1"},{"name":"b","path":"/b","req":"^1"},{"name":"b","req":"1"},
                    {"name":"external","path":null,"req":"*"}]},
                {"id":"c","name":"c","dependencies":[{"name":"d","req":"1"}]},
                {"id":"b","name":"b","dependencies":[{"name":"d","req":"1"}]}
            ]),
            false,
        );
        assert_eq!(status, ExitCode::SUCCESS);
        assert!(err.is_empty());
        assert!(out.starts_with("OK :"));
        assert!(out.ends_with(" 1. d\n 2. b\n 3. c\n 4. a\n"));
    }

    #[test]
    fn dev_cycle_visits_each_member_once() {
        let (status, out, _) = run(
            json!([
                {"id":"a","name":"a","dependencies":[{"name":"b","req":"1","kind":"dev"}]},
                {"id":"b","name":"b","dependencies":[{"name":"a","req":"1"}]}
            ]),
            true,
        );
        assert_eq!(status, ExitCode::SUCCESS);
        assert_eq!(out, " 1. b\n 2. a\n");
    }
}
