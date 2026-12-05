from pathlib import Path

app = Path(defines["app"]).resolve()
files = [str(app)]
# Released updaters copy this exact path with ditto, which follows the source link.
legacy_name = "DotDir Native.app"
symlinks = {"Applications": "/Applications", legacy_name: app.name}

def create_hook(mount_point, options):
    import subprocess
    # Hide only the compatibility link. Following it would hide DotDir itself.
    subprocess.run(["chflags", "-h", "hidden", str(Path(mount_point) / "DotDir Native.app")], check=True)


background = str(Path(defines["background"]).resolve())
window_rect = ((180, 160), (600, 330))
show_toolbar = False
show_sidebar = False
show_status_bar = False
show_pathbar = False
show_tab_view = False
icon_size = 96
text_size = 13
icon_locations = {app.name: (168, 178), "Applications": (432, 178)}
