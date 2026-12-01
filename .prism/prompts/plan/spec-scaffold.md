

## Scaffold
The project starts from the scaffold `{{scaffold_id}}` ({{scaffold_name}}). PRISM generated it before any slice ran, so the layout, manifests, harnesses and registration points already exist: slices adapt and extend it, they do not recreate it.
{{#if scaffold_registration}}
Registration points (the only shared files a new capability area touches): {{scaffold_registration}}.
{{/if}}

{{scaffold_guide}}
