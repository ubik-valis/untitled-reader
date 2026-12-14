# Code signing policy

> **Status:** we're applying for free code signing for open-source projects from
> [SignPath.io](https://about.signpath.io), with a certificate by the
> [SignPath Foundation](https://signpath.org). Until it's approved, the Windows downloads on the
> releases page are **not signed**. The Microsoft Store version (in preparation) is signed by
> Microsoft.
>
> Once approved, Windows builds will carry this note: *Free code signing provided by
> [SignPath.io](https://about.signpath.io), certificate by [SignPath Foundation](https://signpath.org).*

## What gets signed

Only the project's own Windows builds, made from this repository by GitHub Actions on
GitHub-hosted runners ([release workflow](../.github/workflows/release.yml)):

- the app (`UntitledReader.exe`) and the project's own library (`reader_core.dll`) inside it,
- the installers (`UntitledReader-windows-x64-setup.exe`, `UntitledReader-windows-arm64-setup.exe`)
  and the zip downloads.

Nothing is signed that wasn't built by that workflow from a commit in this repository. Every signing
request is approved by hand by an approver below.

## Team roles

| Role | Who |
|---|---|
| Committers and reviewers | [Repository members](https://github.com/ubik-valis/untitled-reader/graphs/contributors) with write access: [@ubik-valis](https://github.com/ubik-valis) |
| Approvers | Repository owner: [@ubik-valis](https://github.com/ubik-valis) |

Changes from anyone else (pull requests) are reviewed by a committer before they're merged. All
team members use multi-factor authentication on GitHub and SignPath.

## Privacy

This program will not transfer any information to other networked systems unless specifically
requested by the user or the person installing or operating it. In detail:

- No account, no analytics, no ads, no crash reporting. Books, notes and settings stay on the device.
- **Sync** is off until the user turns it on, and then goes only to a folder or WebDAV server the
  user chooses (their own storage provider's privacy policy applies there).
- **Links** in books to websites open in the browser only after the user confirms.

The app uses Microsoft's WebView2 (part of Windows) to show pages; Microsoft's privacy statement
applies to Windows and WebView2: <https://privacy.microsoft.com/privacystatement>.

## Reporting

Report a problem with a signed file, or a security issue, as described in
[SECURITY.md](../SECURITY.md).
