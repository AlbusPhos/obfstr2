# HTML steganography templates

All `.html` files in this directory are original, handcrafted templates authored
for `obfstr2` under the repository's MPL-2.0 license. They do not contain
third-party page markup, tracking code, real domains, or personal data.

Templates do not need a slot marker. The `html` storage strategy lightly parses
the selected template, collects safe inline-content insertion points (skipping
raw-text elements such as `<script>` / `<style>`, comments, tags, and attributes),
and shuffles generated hidden elements carrying `data-idx="..."` index markers
and `background(-color):#RRGGBBAA` payload colors into random legal positions
across the document. Decoy hidden elements use out-of-range indices and are
ignored by the decoder.

Templates should contain valid standalone HTML (or a self-contained fragment).
