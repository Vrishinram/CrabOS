.PHONY: build iso run run-headless size clean

build:
	./scripts/build.sh

iso: build
	@ls -lh build/crabos.iso

run:
	./scripts/run.sh --vga

run-headless:
	./scripts/run.sh --headless

size: build
	@ls -lh build/crabos.elf build/crabos.iso
	@size build/crabos.elf 2>/dev/null || readelf -S build/crabos.elf

clean:
	rm -rf target build
