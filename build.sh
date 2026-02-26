#!/data/data/com.termux/files/usr/bin/bash

# Andromix build script for Termux
# Usage: ./build.sh [--release]

set -e

# Ensure TMPDIR is set for Termux
export TMPDIR="${TMPDIR:-$PREFIX/tmp}"
mkdir -p "$TMPDIR"

# Check for Rust
if ! command -v cargo &> /dev/null; then
    echo "Rust not found. Installing..."
    pkg install rust -y
fi

echo "=== Building Andromix ==="
echo "TMPDIR: $TMPDIR"
echo "Rust: $(rustc --version)"
echo ""

if [ "$1" = "--release" ]; then
    echo "Building release..."
    cargo build --release
    BINARY="target/release/andromix"
    echo ""
    echo "Binary size: $(du -h $BINARY | cut -f1)"
    echo ""
    echo "Install with:"
    echo "  cp $BINARY \$PREFIX/bin/andromix"
else
    echo "Building debug..."
    cargo build
    BINARY="target/debug/andromix"
fi

echo ""
echo "Build complete: $BINARY"
echo ""
echo "Run with:"
echo "  $BINARY                           # Uses Claude Code OAuth (if logged in)"
echo "  $BINARY -p 'hello world'          # One-shot prompt"
echo "  $BINARY --info                    # Show environment info"
echo "  $BINARY --resume                  # Resume last session"
echo ""
echo "Or with API key (overrides Claude Code auth):"
echo "  ANTHROPIC_API_KEY=your-key $BINARY"
