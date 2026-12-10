use crate::cli::Shell;

/// Shell code defining `name` as a function that cds into the project
/// `projectsctl open --show` resolves. A program cannot change its parent
/// shell's directory, so the shell has to do the `cd` itself.
pub fn init_script(shell: Shell, name: &str) -> String {
    match shell {
        Shell::Bash | Shell::Zsh => format!(
            r#"{name}() {{
    local dir
    dir="$(command projectsctl open --show "$@")" || return
    cd -- "$dir"
}}
"#
        ),
        Shell::Fish => format!(
            r#"function {name} --description 'cd into a projectsctl project'
    set -l dir (command projectsctl open --show $argv); or return
    cd -- $dir
end
"#
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_define_the_requested_function() {
        assert!(init_script(Shell::Bash, "p").starts_with("p() {"));
        assert!(init_script(Shell::Zsh, "p").starts_with("p() {"));
        assert!(init_script(Shell::Fish, "p").starts_with("function p "));
    }
}
