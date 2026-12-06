_dd_commands=${DOTDIR_COMMANDS-}
unset DOTDIR_COMMANDS
autoload -Uz add-zsh-hook
_dd_before() { printf '\033]633;DotDir;@KEY@;start;%s\007' "${1//$'\a'/ }"; }
_dd_after() { local rc=$?; printf '\033]633;DotDir;@KEY@;%s;%s\007' "$rc" "${PWD//$'\a'/ }"; return "$rc"; }
add-zsh-hook preexec _dd_before
precmd_functions=(_dd_after ${precmd_functions[@]})
if [[ @MODE@ == integrated ]]; then
    _dd_prompt() {
        print -rl -- "$PATH" ${(k)aliases} ${(k)builtins} ${(k)functions} >| "$_dd_commands"
        PROMPT='' RPROMPT=''
        printf '\033]633;DotDir;@KEY@;ready\007'
    }
    add-zsh-hook precmd _dd_prompt
fi
