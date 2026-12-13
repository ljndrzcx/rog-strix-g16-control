Name:           rogd
Version:        1.0.1
Release:        1%{?dist}
Summary:        Lightweight Rust daemon, CLI and TUI for ASUS ROG/TUF laptops on Linux

License:        GPL-3.0-only
URL:            https://github.com/shwk1/rog-strix-g16-control
Source0:        %{url}/archive/refs/tags/v%{version}/%{name}-%{version}.tar.gz

BuildRequires:  cargo >= 1.75
BuildRequires:  rust >= 1.75
BuildRequires:  systemd-rpm-macros

%{?systemd_requires}
Conflicts:      asusctl

%description
Lightweight Rust daemon (rogd), CLI (rogctl) and TUI (rog-tui) to control
ASUS ROG/TUF laptops on Linux by detecting hardware capabilities from sysfs,
hidraw and evdev without depending on asusd/asusctl.

%prep
%autosetup -n rog-strix-g16-control-%{version}

%build
cargo build --locked --release

%check
cargo test --locked

%install
install -Dpm 0755 target/release/rogd %{buildroot}%{_bindir}/rogd
install -Dpm 0755 target/release/rogctl %{buildroot}%{_bindir}/rogctl
install -Dpm 0755 target/release/rog-tui %{buildroot}%{_bindir}/rog-tui
install -Dpm 0644 dist/rogd.service %{buildroot}%{_unitdir}/rogd.service
install -Dpm 0644 config.example.toml %{buildroot}%{_sysconfdir}/rogd/config.toml

%post
%systemd_post rogd.service

%preun
%systemd_preun rogd.service

%postun
%systemd_postun_with_restart rogd.service

%files
%license LICENSE
%doc README.md
%{_bindir}/rogd
%{_bindir}/rogctl
%{_bindir}/rog-tui
%{_unitdir}/rogd.service
%dir %{_sysconfdir}/rogd
%config(noreplace) %{_sysconfdir}/rogd/config.toml

%changelog
* Sun Dec 13 2026 shwk1 <https://github.com/shwk1> - 1.0.0-1
- 1.0.0 "Karane": rename to rogd (package, paths, NixOS option)
- Initial RPM package for capability-based ROG/TUF support
