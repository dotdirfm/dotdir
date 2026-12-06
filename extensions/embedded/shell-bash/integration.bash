_dd_commands=${DOTDIR_COMMANDS-}
unset DOTDIR_COMMANDS
if [[ $DOTDIR_LOGIN == 1 ]]; then
    unset DOTDIR_LOGIN
    [[ ! -r /etc/profile ]] || source /etc/profile
    for _dd_file in ~/.bash_profile ~/.bash_login ~/.profile; do
        if [[ -r $_dd_file ]]; then source "$_dd_file"; break; fi
    done
elif [[ -r ~/.bashrc ]]; then source ~/.bashrc; fi
# Preserve existing debugger traps.
[[ -z $(trap -p DEBUG) ]] || return
_dd_busy=1
_dd_before() {
    [[ $_dd_busy == 0 && $1 != _dd_after ]] || return 0
    _dd_busy=1
    printf '\033]633;DotDir;@KEY@;start;%s\007' "${1//$'\a'/ }"
}
_dd_after() {
    local rc=$?
    printf '\033]633;DotDir;@KEY@;%s;%s\007' "$rc" "${PWD//$'\a'/ }"
    return "$rc"
}
_dd_prompt() {
    if [[ @MODE@ == integrated ]]; then
        { printf '%s\n' "$PATH"; compgen -A alias -A builtin -A function; } >| "$_dd_commands"
        PS1=''
        printf '\033]633;DotDir;@KEY@;ready\007'
    fi
}
PROMPT_COMMAND="_dd_after; ${PROMPT_COMMAND:-:}"$'\n''_dd_prompt; _dd_busy=0'
trap '_dd_before "$BASH_COMMAND"' DEBUG
