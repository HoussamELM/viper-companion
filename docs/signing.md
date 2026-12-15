# Code signing

Releases aren't code-signed yet, so Windows SmartScreen shows a warning the first time someone runs the app. Signing removes the "unknown publisher" part of that warning and, over time, the warning itself.

The release workflow (`.github/workflows/release.yml`) is ready for free signing through the [SignPath Foundation](https://signpath.org), which signs open-source projects at no cost. Until it's set up, the signing step is skipped and releases are published unsigned.

## How to turn it on (maintainer only)

1. On [signpath.org](https://signpath.org), read the SignPath Foundation's conditions for open-source projects and apply for the `HoussamELM/viper-companion` repository. The application has to come from the project owner, and approval can take a few weeks.
2. When approved, SignPath sets up an organisation with a project. Name the project `viper-companion` and the signing policy `release-signing` (or change the two slugs in `release.yml`).
3. In SignPath, link the project to this GitHub repository as a trusted build system, as their onboarding explains.
4. In the GitHub repository, go to **Settings → Secrets and variables → Actions**:
   - add a secret `SIGNPATH_API_TOKEN` with an API token from SignPath, and
   - add a variable `SIGNPATH_ORGANIZATION_ID` with your SignPath organisation ID.
5. Push a new tag, for example `v1.1.1`. The workflow builds the exe, sends it to SignPath, waits for the signed file and publishes it.

## Checking a download today

Every release built by the workflow has a [GitHub build attestation](https://docs.github.com/actions/security-for-github-actions/using-artifact-attestations). To check that a downloaded file was built from this repository:

```powershell
gh attestation verify ViperCompanion.exe --repo HoussamELM/viper-companion
```

You can also compare the file's hash with `SHA256SUMS.txt` on the release page:

```powershell
Get-FileHash ViperCompanion.exe
```
