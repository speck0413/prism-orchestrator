Release acceptance round {{round}} found problems in the finished product. Walk-through percent: {{percent}}. Every issue below was observed in the running application or by PRISM's own checks, and each one needs a fix.
{{#each issues}}
- {{id}} [{{severity}}] {{title}} (area: {{area}}, found by: {{origin}})
  Steps: {{repro}}
  Expected: {{expected}}
  Actual: {{actual}}
  Evidence: {{evidence}}
  Suspected files: {{files}}
{{/each}}
Full report: {{report}}
