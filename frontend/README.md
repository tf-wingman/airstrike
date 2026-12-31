# AirStrike workspace

Use the current Node.js LTS release. From this directory, run

```sh
npm ci
npm test
npm run build
```

The build includes the fonts and third-party notices. The Rust backend serves `dist/` at http://127.0.0.1:8711/ by default.

For local UI development, start the Rust server and run `npm run dev`. Open the local address that Vite prints. Vite forwards `/api` to the default backend and preserves the browser's host and origin. These requests use the running server's data.

## Workspace behavior

- Use **Products** to register the source or other inputs and a separate test repository. Selecting a product opens its plan.
- **Plan**, **Suites** and **Runs** separate design decisions, test descriptions and execution evidence. A link can identify a product, case, variant and Git revision.
- **My Profile** sets workflow preferences and appearance. The sidebar theme selector applies the same six palettes without leaving the current editor.
- **Coordinator** receives the visible selection and draft state. It can request changes to suite definitions and test descriptions. The backend enforces permissions and checks revisions.

## Development checks

Run `npm run typecheck` for TypeScript checks. To test one area, use a command such as `npm test -- src/suites`. Vitest uses fixtures and simulated requests. It does not require a running server or a Codex session.
