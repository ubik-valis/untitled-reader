# Security

Please report security problems privately through GitHub: open the repository's **Security**
tab and choose **Report a vulnerability**. Please don't open a public issue for them.

You can expect a first answer within a week. Fixes go into the next release, and the release
notes say what was fixed.

## What the apps do to stay safe

- Book files are treated as untrusted: size limits for every file, limits for XML (no entity
  expansion), paths that leave the book are refused, and protected (DRM) books are refused.
- Scripts inside books are removed, and every chapter carries a content security policy that
  allows only the reader's own script and no network access.
- The web views load nothing but the open book. Links to websites open in the browser only
  after the reader confirms.
- No accounts, servers, analytics or third-party SDKs.
