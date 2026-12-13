Name:           rog-g614
Version:        0.2.0
Release:        1%{?dist}
Summary:        Lightweight Rust daemon, CLI and TUI for ASUS ROG/TUF laptops on Linux

License:        MIT
URL:            https://github.com/shwk1/rog-strix-g16-control
Source0:        %{url}/archive/refs/tags/v%{version}/%{name}-%{version}.tar.gz

BuildRequires:  cargo >= 1.75
BuildRequires:  rust >= 1.75
BuildRequires:  systemd-rpm-macros

%{?systemd_requires}
Conflicts:      asusctl

%description
Lightweight Rust daemon (rog-g614d), CLI (rogctl) and TUI (rog-tui) to control
ASUS ROG/TUF laptops on Linux by detecting hardware capabilities from sysfs,
hidraw and evdev without depending on asusd/asusctl.

%prep
%autosetup -n rog-strix-g16-control-%{version}

%build
cargo build --locked --release

%check
cargo test --locked

%install
install -Dpm 0755 target/release/rog-g614d %{buildroot}%{_bindir}/rog-g614d
install -Dpm 0755 target/release/rogctl %{buildroot}%{_bindir}/rogctl
install -Dpm 0755 target/release/rog-tui %{buildroot}%{_bindir}/rog-tui
install -Dpm 0644 dist/rog-g614d.service %{buildroot}%{_unitdir}/rog-g614d.service
install -Dpm 0644 config.example.toml %{buildroot}%{_sysconfdir}/rog-g614/config.toml

%post
%systemd_post rog-g614d.service

%preun
%systemd_preun rog-g614d.service

%postun
%systemd_postun_with_restart rog-g614d.service

%files
%license LICENSE
%doc README.md
%{_bindir}/rog-g614d
%{_bindir}/rogctl
%{_bindir}/rog-tui
%{_unitdir}/rog-g614d.service
%dir %{_sysconfdir}/rog-g614
%config(noreplace) %{_sysconfdir}/rog-g614/config.toml

%changelog
* Sun Dec 13 2026 shwk1 <https://github.com/shwk1> - 0.2.0-1
- Initial RPM package for capability-based ROG/TUF support
