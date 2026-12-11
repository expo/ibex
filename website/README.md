# Ibex website

The Ibex website, built with [exact3](https://github.com/expo/exact3) as a static site and hosted on [EAS Hosting](https://docs.expo.dev/eas/hosting/introduction/) at https://ibex.expo.dev (the EAS Hosting alias is https://ibex.expo.app).

## Build it

The build runs the exact3 CLI with Cargo. It reads an exact3 checkout next to this repo (`../../exact3` from this folder). Set `EXACT3` to use a checkout somewhere else.

```sh
git clone https://github.com/expo/exact3.git   # next to ibex
cd ibex/website
bun run build    # writes dist/
bun run start    # serves dist/ locally
```

The first build compiles the CLI, which takes about a minute.

## Deploy it

`hosting/` holds the EAS project (`expo/ibex`), because EAS reads an Expo `app.json` and this folder's `app.json` is Exact's. You need access to the `expo` account on EAS.

```sh
bun run build
cd hosting
npx eas-cli@latest deploy --export-dir ../dist          # a preview URL
npx eas-cli@latest deploy --export-dir ../dist --prod   # https://ibex.expo.dev
```
