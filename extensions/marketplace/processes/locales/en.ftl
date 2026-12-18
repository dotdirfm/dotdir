# Panel · actions.
panel-actions-view-process-information = View Process Information

# Panel · actions.
panel-actions-reveal-executable = Reveal Executable

# Panel · actions.
panel-actions-force-terminate = Force terminate

# Panel · actions.
panel-actions-terminate = Terminate

# Panel · actions. $verb is the action label. $name is the display name. $pid is the process identifier.
panel-actions-pid-unsaved-work-may-be = { $verb } { $name } (PID { $pid })? Unsaved work may be lost.

# Panel · actions. $verb is the action label.
panel-actions-process = { $verb } process…

# Panel · snapshot.
panel-snapshot-process = Process

# Panel · snapshot.
panel-snapshot-memory = Memory

# Panel · snapshot.
panel-snapshot-user = User

# Panel · snapshot.
panel-snapshot-status = Status

# Panel · snapshot.
panel-snapshot-parent-pid = Parent PID

# Panel · snapshot.
panel-snapshot-uptime = Uptime

# Panel · snapshot.
panel-snapshot-virtual = Virtual

# Panel · snapshot.
panel-snapshot-read = Read

# Panel · snapshot.
panel-snapshot-written = Written

# Panel · snapshot.
panel-snapshot-f3-details-enter-reveal-executable = F3 details · Enter reveal executable · Delete terminate

# Panel · details. $name is the display name. $pid is the process identifier. $parent is the parent process identifier. $user is the process owner. $status is the current status text. $cpu is the CPU usage. $memory is the memory usage. $seconds is the duration in seconds. $virtualSize is the virtual memory size. $read is the amount read. $written is the amount written. $path is the affected path.
panel-details-process-pid-parent-pid-user-status = Process    { $name }
    PID        { $pid }
    Parent PID { $parent }
    User       { $user }
    Status     { $status }
    CPU        { $cpu }
    Memory     { $memory }
    Uptime     { $seconds } seconds
    Virtual    { $virtualSize }
    Read       { $read }
    Written    { $written }
    Executable { $path }
