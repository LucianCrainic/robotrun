# The RobotRun desktop app for every RPM distribution with glibc 2.34+ (Fedora,
# RHEL / Rocky / Alma 9 and 10, openSUSE): the self-contained app directory
# (packaging/linux/appdir.sh) under /opt, with a command and a menu entry.
# Built by packaging/linux/package-gui.sh, which defines app_dir and pkg_version.
#
# The directory carries WebKitGTK 4.1, libsoup 3, GTK and glib, so automatic
# dependencies are off: it requires only what an AppImage leaves to the system,
# by library name because package names differ between distributions.

%global debug_package %{nil}
# Bundled libraries stay as built: no stripping, build-id links or rpath checks.
%global __os_install_post %{nil}
%global __arch_install_post %{nil}
%global _build_id_links none
# xz -9 packs the bundled libraries about 15% smaller than the default zstd -19.
# rpm has read xz payloads since 4.7 (RHEL 9 has 4.16).
%define _binary_payload w9.xzdio

Name:           robotrun-desktop
Version:        %{pkg_version}
Release:        1
Summary:        Explore, filter and run Robot Framework tests (desktop app)
License:        MIT
URL:            https://github.com/LucianCrainic/robotrun
ExclusiveArch:  x86_64 aarch64
AutoReqProv:    no

Requires:       libc.so.6(GLIBC_2.34)(64bit)
Requires:       libgtk-3.so.0()(64bit)
Requires:       libGL.so.1()(64bit)
Requires:       libEGL.so.1()(64bit)
Requires:       libgbm.so.1()(64bit)
# Mesa's drivers: Fedora's and RHEL's name, then openSUSE's.
Requires:       (mesa-dri-drivers or Mesa-dri)
Recommends:     xdg-utils

%description
RobotRun discovers Robot Framework suites, filters them by name and tag
expressions, runs them in the Python environment you pick and keeps every
run's results, log and report. It brings its own WebKitGTK, so it also runs on
distributions that do not ship WebKitGTK 4.1.

%prep

%build

%install
mkdir -p %{buildroot}/opt %{buildroot}%{_bindir} \
    %{buildroot}%{_datadir}/applications \
    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps
cp -a %{app_dir} %{buildroot}/opt/robotrun-desktop
test -x %{buildroot}/opt/robotrun-desktop/AppRun

cat > %{buildroot}%{_bindir}/robotrun-desktop <<'EOF'
#!/bin/sh
exec /opt/robotrun-desktop/AppRun "$@"
EOF
chmod 755 %{buildroot}%{_bindir}/robotrun-desktop

cp -L %{buildroot}/opt/robotrun-desktop/.DirIcon \
    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps/robotrun-desktop.png

cat > %{buildroot}%{_datadir}/applications/robotrun-desktop.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=RobotRun
GenericName=Robot Framework Test Runner
Comment=Explore, filter and run Robot Framework tests
Exec=robotrun-desktop %f
Icon=robotrun-desktop
Terminal=false
Categories=Development;
EOF

%files
# Directories 0755 whatever the app directory says: the app runs as every user.
# Files keep their modes; the libraries' symlinks are always 0777.
%defattr(-,root,root,0755)
/opt/robotrun-desktop
%{_bindir}/robotrun-desktop
%{_datadir}/applications/robotrun-desktop.desktop
%{_datadir}/icons/hicolor/128x128/apps/robotrun-desktop.png
