set -g __dd_commands "$DOTDIR_COMMANDS"
set -e DOTDIR_COMMANDS
function __dd_start --on-event fish_preexec
    printf '\033]633;DotDir;@KEY@;start;%s\007' (string replace -a \a ' ' -- "$argv[1]" | string collect)
end

function __dd_status --on-event fish_prompt
    set -l rc $status
    printf '\033]633;DotDir;@KEY@;%s;%s\007' $rc "$PWD"
    if test '@MODE@' = integrated
        begin
            string join : $PATH
            builtin -n
            functions -n | string split ', '
        end >$__dd_commands
        printf '\033]633;DotDir;@KEY@;ready\007'
    end
end

if test '@MODE@' = integrated
    function fish_prompt
    end
    function fish_right_prompt
    end
end
