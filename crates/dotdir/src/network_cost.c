#include <Network/Network.h>
#include <stdatomic.h>

// Keep one monitor for the process lifetime. Wait for the initial path before fetching.
bool dotdir_network_allows_fetch(void) {
    static dispatch_once_t once;
    static nw_path_monitor_t monitor;
    static atomic_bool allowed;
    dispatch_once(&once, ^{
        monitor = nw_path_monitor_create();
        nw_path_monitor_set_update_handler(monitor, ^(nw_path_t path) {
            atomic_store(&allowed, nw_path_get_status(path) == nw_path_status_satisfied &&
                         !nw_path_is_expensive(path) && !nw_path_is_constrained(path));
        });
        nw_path_monitor_set_queue(monitor, dispatch_get_global_queue(QOS_CLASS_UTILITY, 0));
        nw_path_monitor_start(monitor);
    });
    return atomic_load(&allowed);
}
