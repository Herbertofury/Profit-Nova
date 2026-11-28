#let project = json("brief.json")
#set page(paper: "us-letter", margin: (x: 0.8in, y: 0.7in))
#set text(font: "Libertinus Serif", size: 12pt)
#set par(leading: 0.66em)

#line(length: 100%, stroke: 3pt + rgb("#176d61"))
#text(fill: rgb("#176d61"), weight: "bold")[FIELD NOTES · PROFIT NOVA]
#heading(level: 1, project.title)
#text(project.audience)

#heading(level: 2)[What you’ll do]
#text(project.objective)

#heading(level: 2)[Checklist]
#enum(..project.checklist.map(item => text(item)))

#v(0.5em)
#line(length: 100%, stroke: 0.5pt + rgb("#a1aeaa"))
#text(size: 10pt)[Keep this handout with your project notes.]
