# Legal Brain — everyday commands.
# Everything here works offline with the standard Rust toolchain.

CARGO ?= cargo
BIN   := target/release/legalbrain

.PHONY: all build run dev test test-live doctor check fmt clean size user

all: build

build:
	$(CARGO) build --release
	@ls -lh $(BIN) | awk '{print "  binary:", $$5}'

run: build
	./$(BIN) serve

# Run with an explicit data directory, handy for trying the app locally.
dev:
	LB_DATA_DIR=./data $(CARGO) run --release -- serve

test:
	$(CARGO) test --release

# The two live-HTTPS tests, which need outbound network access.
test-live:
	$(CARGO) test --release -p lb-net --test tls_live -- --ignored

doctor: build
	./$(BIN) doctor

check:
	$(CARGO) check --all-targets

fmt:
	$(CARGO) fmt --all

# Create a member account: make user NAME=ali AGENTS=research,contract TOKENS=500000
user: build
	./$(BIN) user add $(NAME) --agents $(or $(AGENTS),research) --tokens $(or $(TOKENS),0)

size: build
	@size $(BIN) 2>/dev/null || ls -lh $(BIN)

clean:
	$(CARGO) clean
