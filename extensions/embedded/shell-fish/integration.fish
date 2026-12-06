function __dd_start --on-event fish_preexec
    printf '\033]633;DotDir;@KEY@;start;%s\007' (string replace -a \a ' ' -- "$argv[1]" | string collect)
end

function __dd_status --on-event fish_prompt
    set -l rc $status
    printf '\033]633;DotDir;@KEY@;%s;%s\007' $rc "$PWD"
    if test '@MODE@' = integrated
        printf '\033]633;DotDir;@KEY@;ready\007'
    end
end

if test '@MODE@' = integrated
    function fish_prompt
    end
    function fish_right_prompt
    end
end
