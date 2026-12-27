// A sound with beats, for effects that read one (written by sound.py).
function setup(comp, layer, effect) {
    var io = new ImportOptions(new File("/private/tmp/bae-sweep/beats.wav"));
    comp.layers.add(app.project.importFile(io)).moveToEnd();
}
