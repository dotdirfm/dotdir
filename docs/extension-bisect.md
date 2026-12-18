# Find a misbehaving extension

Reproduce the problem in a local folder. Run **F1 → Extensions: Start or
Continue Bisect** in that window. Start by checking whether the symptom goes
away with third-party VS Code extensions turned off. After each reload, try
the same steps and run the command again to report the result.

Trials group extensions with enabled dependencies. Native services and
DotDir's adapter stay active. A trial never enables a disabled extension or
changes trust. Trials only affect this window and pause when the folder
changes. The profile keeps one checkpoint. After a crash or restart the
normal extension settings are active. Return to the folder and run the
command to resume. Use **Extensions: Reset Bisect** to discard the checkpoint.

A result identifies a possible cause. Multiple independent problems,
intermittent failures and interactions between extensions can mislead the
search. The final test disables only the suspected group. When the group
contains one extension, the result offers a separate action to disable it
in the profile. Otherwise review its dependencies in Extensions.
