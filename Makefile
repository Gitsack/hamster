.PHONY: dev

dev: rust/web/node_modules/.hamster-installed
	@scripts/cargo.sh build --locked -p hamster-server
	@node rust/web/dev.mjs

rust/web/node_modules/.hamster-installed: rust/web/package.json rust/web/package-lock.json
	npm --prefix rust/web ci --include=dev
	@touch $@
