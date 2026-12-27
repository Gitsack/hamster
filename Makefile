.PHONY: dev

dev: web/node_modules/.hamster-installed
	@scripts/cargo.sh build --locked -p hamster-server
	@node web/dev.mjs

web/node_modules/.hamster-installed: web/package.json web/package-lock.json
	npm --prefix web ci --include=dev
	@touch $@
