Name:           figma
Version:        1.0.0
Release:        1%{?dist}
Summary:        Fast, lightweight native Rust Figma Desktop client

License:        MIT
URL:            https://github.com/Finn-Technologies/Figma-Rust

Requires:       gtk3
Requires:       webkit2gtk4.1
Requires:       libsoup3

%global debug_package %{nil}

%description
Native Rust Figma Desktop client for Linux (Wayland & X11) with an integrated
tab bar, default-browser OAuth login, built-in local font server, and built-in
MCP server.

%install
install -Dm755 %{?_binary_path:%{_binary_path}}%{!?_binary_path:%{_sourcedir}/figma} %{buildroot}%{_bindir}/figma
install -Dm644 %{_sourcedir}/figma.desktop %{buildroot}%{_datadir}/applications/figma.desktop
install -Dm644 %{_sourcedir}/figma.svg %{buildroot}%{_datadir}/icons/hicolor/scalable/apps/figma.svg

%post
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q %{_datadir}/applications || :
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor || :
fi

%postun
if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database -q %{_datadir}/applications || :
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -q -t -f %{_datadir}/icons/hicolor || :
fi

%files
%{_bindir}/figma
%{_datadir}/applications/figma.desktop
%{_datadir}/icons/hicolor/scalable/apps/figma.svg
