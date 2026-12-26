//! Arbeiter, die mit ihrem Chat auf den Server umziehen: wer mitkann, und mit welchem
//! Ordner, welchen Argumenten und welchem Hinweis er dort weitermacht.

use serde::{Deserialize, Serialize};

use super::moving::{Landed, MoveIn, Placed, below};
use crate::worker::args::{Spec, valid_name};

/// Gespräch des Arbeiters an Stelle `i` im `tar`; daneben ohne Endung der Ordner seiner Unteragenten.
pub fn log_name(i: usize) -> String {
    format!("crew-{i}.jsonl")
}

pub fn companion_name(i: usize) -> String {
    format!("crew-{i}")
}

/// Ein Arbeiter, der auf dem Laptop bleibt, und warum.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stay {
    pub name: String,
    pub problem: String,
}

fn is_windows_path(a: &str) -> bool {
    let b = a.as_bytes();
    b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

impl MoveIn {
    /// Wer dort weitermachen kann, mit den Pfaden des Servers. `exists`: gibt es diesen Pfad
    /// dort? `taken`: läuft dort schon einer dieses Namens?
    pub fn crew_there(&self, placed: &[Placed], exists: impl Fn(&str) -> bool, taken: impl Fn(&str) -> bool) -> (Vec<Spec>, Vec<Stay>) {
        let (mut go, mut stay) = (Vec::new(), Vec::new());
        for spec in &self.crew {
            match self.one_there(spec, placed, &exists, &taken) {
                Ok(s) => go.push(s),
                Err(problem) => stay.push(Stay { name: spec.name.clone(), problem: problem.into() }),
            }
        }
        // Wer auf einen wartet, der hier bleibt, käme dort nie dran.
        while let Some(i) = go.iter().position(|s: &Spec| s.after.iter().any(|a| !go.iter().any(|o| o.name == *a))) {
            stay.push(Stay { name: go.remove(i).name, problem: "it waits for a worker that stays on the laptop".into() });
        }
        (go, stay)
    }

    fn one_there(&self, spec: &Spec, placed: &[Placed], exists: &impl Fn(&str) -> bool, taken: &impl Fn(&str) -> bool) -> Result<Spec, &'static str> {
        if !valid_name(&spec.name) || taken(&spec.name) {
            return Err("a worker of that name already runs on the server");
        }
        let lost = |p: &str| placed.iter().any(|c| c.to.is_empty() && below(p, &c.from).is_some());
        let there = |p: &str| self.there(p, placed).filter(|t| !lost(p) && exists(t));
        let cwd = there(&spec.cwd).ok_or("its folder is not on the server")?;
        let map = |a: &String| if is_windows_path(a) { there(a) } else { Some(a.clone()) };
        let extra = spec.extra.iter().map(map).collect::<Option<_>>().ok_or("it was started with a file that is only on the laptop")?;
        Ok(Spec { cwd, extra, ..spec.clone() })
    }

    /// Was ein Arbeiter nach dem Umzug wissen muss; steht vor dem Anstoß, weiterzumachen.
    pub fn worker_news(&self, landed: &Landed, cwd: &str) -> String {
        format!("{} Your working directory is now {cwd}.", self.changed("this worker", landed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HERE: &str = r"C:\Users\x\Repos";

    fn worker(name: &str, cwd: &str) -> Spec {
        Spec { name: name.into(), cwd: format!(r"{HERE}\{cwd}"), ..Spec::default() }
    }

    fn there(crew: Vec<Spec>) -> (Vec<Spec>, Vec<(String, String)>) {
        let m = MoveIn { local_root: HERE.into(), repos_root: "/r".into(), crew, ..MoveIn::default() };
        let placed = [
            Placed { from: format!(r"{HERE}\api"), to: "/r/wt/api-moved".into(), ..Placed::default() },
            Placed { from: format!(r"{HERE}\kaputt"), problem: "x".into(), ..Placed::default() },
        ];
        let (go, stay) = m.crew_there(&placed, |p| !p.contains("fehlt"), |n| n == "belegt");
        (go, stay.into_iter().map(|s| (s.name, s.problem)).collect())
    }

    #[test]
    fn a_worker_goes_on_in_the_folder_and_with_the_files_of_the_server() {
        let args = ["--mcp-config", r"C:\Users\x\Repos\api\mcp.json", "--allowedTools", "Bash(git:*)"].map(String::from).to_vec();
        let (go, stay) = there(vec![Spec { extra: args, resume: Some("s".into()), ..worker("w1", "api/src") }]);
        assert!(stay.is_empty());
        assert_eq!((go[0].cwd.as_str(), go[0].resume.as_deref()), ("/r/wt/api-moved/src", Some("s")));
        assert_eq!(go[0].extra, ["--mcp-config", "/r/wt/api-moved/mcp.json", "--allowedTools", "Bash(git:*)"]);
    }

    #[test]
    fn a_worker_that_would_not_run_there_stays() {
        let extra = |a: &str| Spec { extra: vec![a.into()], ..worker("datei", "api") };
        let (go, stay) = there(vec![worker("belegt", "api"), worker("ordner", "fehlt"), worker("nicht-da", "kaputt"), extra(r"D:\geheim.json"), worker("gut", "api")]);
        assert_eq!(go.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["gut"]);
        assert_eq!(stay.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), ["belegt", "ordner", "nicht-da", "datei"]);
    }

    #[test]
    fn a_chain_goes_together_or_stays_from_the_missing_link_on() {
        let after = |n: &str, a: &str, cwd: &str| Spec { after: vec![a.into()], ..worker(n, cwd) };
        let (go, _) = there(vec![after("c", "b", "api"), after("b", "a", "api"), worker("a", "api")]);
        assert_eq!(go.len(), 3);
        let (go, stay) = there(vec![after("c", "b", "api"), after("b", "a", "api"), worker("a", "fehlt")]);
        assert!(go.is_empty() && stay.len() == 3, "{stay:?}");
    }
}
