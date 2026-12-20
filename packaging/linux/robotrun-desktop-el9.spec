# The RobotRun desktop app for RHEL / Rocky / Alma 9, which have no WebKitGTK 4.1:
# the self-contained app directory (packaging/linux/appdir.sh) under /opt, with
# a command and a menu entry. Built by packaging/linux/el9-rpm.sh.
#
# The directory carries WebKitGTK 4.1, libsoup 3, GTK, glib, libstdc++ and
# FreeType, so automatic dependencies are off: it requires only the desktop
# libraries an AppImage leaves to the system, which RHEL 9 has.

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
Release:        1%{?dist}
Summary:        Explore, filter and run Robot Framework tests (desktop app)
License:        MIT
URL:            https://github.com/LucianCrainic/robotrun
Source0:        robotrun-desktop-%{_arch}-linux.tar.xz
ExclusiveArch:  x86_64 aarch64
AutoReqProv:    no

Requires:       glibc >= 2.34
Requires:       gtk3
Requires:       mesa-libGL
Requires:       mesa-libEGL
Requires:       mesa-libgbm
Requires:       mesa-dri-drivers
Recommends:     xdg-utils
# The Fedora / RHEL 10 package of the same app (system WebKitGTK 4.1).
Conflicts:      robot-run

%description
RobotRun discovers Robot Framework suites, filters them by name and tag
expressions, runs them in the Python environment you pick and keeps every
run's results, log and report. This build brings its own WebKitGTK 4.1 for
RHEL 9 and its rebuilds.

%prep

%build

%install
mkdir -p %{buildroot}/opt %{buildroot}%{_bindir} \
    %{buildroot}%{_datadir}/applications \
    %{buildroot}%{_datadir}/icons/hicolor/128x128/apps
tar -xJf %{SOURCE0} -C %{buildroot}/opt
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
# Directories 0755 whatever the archive says: the app runs as every user.
# Files keep their modes; the libraries' symlinks are always 0777.
%defattr(-,root,root,0755)
/opt/robotrun-desktop
%{_bindir}/robotrun-desktop
%{_datadir}/applications/robotrun-desktop.desktop
%{_datadir}/icons/hicolor/128x128/apps/robotrun-desktop.png
