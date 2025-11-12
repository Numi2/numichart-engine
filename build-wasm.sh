#!/bin/bash
# Build script for chart-engine-wasm that automatically patches the deprecated field

set -e

echo "🔨 Building WASM package..."
wasm-pack build --target bundler --out-name chart_engine --out-dir web/volumeprofile-btc/pkg crates/chart-engine-wasm

echo "🔧 Applying patch to filter deprecated maxInterStageShaderComponents field..."
PATCH_FILE="web/volumeprofile-btc/pkg/chart_engine_wasm.js"

if [ -f "$PATCH_FILE" ]; then
    # Check if patch is already applied
    if ! grep -q "Workaround: Filter out deprecated" "$PATCH_FILE"; then
        # Use Node.js to apply the patch reliably
        node << 'EOF'
const fs = require('fs');
const path = 'web/volumeprofile-btc/pkg/chart_engine_wasm.js';

let content = fs.readFileSync(path, 'utf8');

// Pattern to match the requestDevice function
const pattern = /(imports\.wbg\.__wbg_requestDevice_a420ce594b90ac7c = function\(arg0, arg1\) \{)(\s+const ret = arg0\.requestDevice\(arg1\);\s+return ret;\s+\};)/;

if (pattern.test(content)) {
    const replacement = `$1
        // Workaround: Filter out deprecated maxInterStageShaderComponents field
        // that browsers don't recognize in WebGPU API
        if (arg1 && arg1.requiredLimits) {
            const filteredLimits = { ...arg1.requiredLimits };
            delete filteredLimits.maxInterStageShaderComponents;
            arg1 = { ...arg1, requiredLimits: filteredLimits };
        }
        const ret = arg0.requestDevice(arg1);
        return ret;
    };`;
    content = content.replace(pattern, replacement);
    fs.writeFileSync(path, content, 'utf8');
    console.log('✅ Patch applied successfully');
} else {
    console.log('⚠️  Could not find pattern to patch (may already be patched)');
}
EOF
        echo "✅ Patch applied successfully"
    else
        echo "✅ Patch already applied"
    fi
else
    echo "❌ Error: $PATCH_FILE not found"
    exit 1
fi

echo "📦 WASM package built and patched successfully!"
