"use strict";
// ---------------------------------------------------------------------------
// 3D-Abtauchen für die Welt-Kugel: Statt der flachen, gestreckten Satellitenkarte fliegt Nova in ein echtes 3D-Gelände
// (CesiumJS, schon dabei): Berge in 3D (Esri-Höhenmodell, frei), Satellitenbild + Straßen-/Ortsnamen, ein 3D-Pfeil, der
// auf den Ort zeigt, und Wasser, das sich bewegt. Flieger/Schiffe (nur auf Zuruf) fliegen/fahren live in 3D mit.
// Lädt erst beim ersten Abtauchen; klappt etwas nicht, bleibt die alte 2D-Ansicht.
// ---------------------------------------------------------------------------
const K3 = { el: null, viewer: null, C: null, laden: null, fehler: "", sichtbar: false, ziel: null, zielH: 0, flugStart: 0,
  heading: 0, letzt: 0, pfeil: [], flieger: new Map(), schiffe: new Map(), t0: 0, wasser: null };

const K3_FLIEGER = "data:image/svg+xml;utf8," + encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48" viewBox="-12 -12 24 24"><path d="M0-10 2.2-2.5 10 2v2.4L2.2 2.2 1.6 7.5 4.2 9.5V11L0 10 -4.2 11V9.5L-1.6 7.5-2.2 2.2-10 4.4V2L-2.2-2.5Z" fill="#effcff" stroke="#03202a" stroke-width="0.9"/></svg>`);
const K3_SCHIFF = "data:image/svg+xml;utf8," + encodeURIComponent(
  `<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="-8 -10 16 20"><path d="M0-9 4-3V8H-4V-3Z" fill="#6ef0ff" stroke="#03202a" stroke-width="1"/></svg>`);

// Wasser: Pixel, die im Satellitenbild nach Wasser aussehen (blau/türkis, eher dunkel), bekommen Wellen + Glanz.
// Die Wellen hängen an der echten Weltposition (Tiefe → Weltkoordinate), drehen also nicht mit der Kamera mit.
const K3_WASSER = `
uniform sampler2D colorTexture;
uniform sampler2D depthTexture;
uniform float zeit;
in vec2 v_textureCoordinates;
void main() {
  vec4 c = texture(colorTexture, v_textureCoordinates);
  float d = czm_readDepth(depthTexture, v_textureCoordinates);
  if (d >= 1.0) { out_FragColor = c; return; }
  vec3 k = c.rgb;
  float lum = dot(k, vec3(0.3, 0.55, 0.15));
  float blau = k.b - max(k.r, k.g * 0.88);
  float wasser = smoothstep(0.0, 0.07, blau) * (1.0 - smoothstep(0.34, 0.52, lum));
  if (wasser < 0.01) { out_FragColor = c; return; }
  vec4 eye = czm_windowToEyeCoordinates(gl_FragCoord.xy, d);
  vec3 w = (czm_inverseView * eye).xyz;
  float L = max(18.0, -eye.z * 0.01);
  vec3 p = w / L;
  float t = zeit;
  float h = sin(p.x * 1.3 + p.y * 0.7 + t * 1.6) * 0.5 + sin(p.y * 1.1 - p.z * 0.9 - t * 1.25) * 0.35 + sin((p.x + p.z) * 2.3 + t * 2.4) * 0.15;
  float glanz = pow(max(0.0, h), 3.0);
  vec3 farbe = k * (0.9 + 0.14 * h) + vec3(0.6, 0.8, 0.9) * glanz * 0.22;
  out_FragColor = vec4(mix(k, farbe, wasser), c.a);
}`;

function k3Bauen() {
  if (K3.laden) return K3.laden;
  K3.laden = (async () => {
    if (typeof cesiumBibliothek !== "function") throw new Error("3D fehlt");
    const C = await cesiumBibliothek();
    C.Ion.defaultAccessToken = "";
    const body = document.querySelector("#cockpit .ck-body");
    const el = document.createElement("div");
    el.id = "ck-3d"; el.className = "ck-3d";
    body.insertBefore(el, document.getElementById("ck-focus"));
    K3.el = el;
    let terrain;
    try { terrain = await C.ArcGISTiledElevationTerrainProvider.fromUrl("https://elevation3d.arcgis.com/arcgis/rest/services/WorldElevation3D/Terrain3D/ImageServer"); }
    catch (e) { console.warn("Gelände:", e); terrain = new C.EllipsoidTerrainProvider(); }
    const viewer = new C.Viewer(el, {
      baseLayer: false, baseLayerPicker: false, geocoder: false, homeButton: false, sceneModePicker: false,
      navigationHelpButton: false, animation: false, timeline: false, fullscreenButton: false, infoBox: false,
      selectionIndicator: false, terrainProvider: terrain, requestRenderMode: false,
    });
    const sc = viewer.scene;
    const sat = viewer.imageryLayers.addImageryProvider(new C.UrlTemplateImageryProvider({
      url: "https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}", maximumLevel: 19, credit: "Esri, Maxar, Earthstar Geographics" }));
    if (typeof c3Blaustich === "function") c3Blaustich(C, viewer, sat);
    const strassen = viewer.imageryLayers.addImageryProvider(new C.UrlTemplateImageryProvider({
      url: "https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Transportation/MapServer/tile/{z}/{y}/{x}", maximumLevel: 19, credit: "Esri" }));
    strassen.alpha = 0.85;
    viewer.imageryLayers.addImageryProvider(new C.UrlTemplateImageryProvider({
      url: "https://server.arcgisonline.com/ArcGIS/rest/services/Reference/World_Boundaries_and_Places/MapServer/tile/{z}/{y}/{x}", maximumLevel: 19, credit: "Esri" }));
    if (typeof c3Blaustich !== "function") sc.globe.baseColor = C.Color.fromCssColorString("#0b1d26");
    sc.globe.depthTestAgainstTerrain = true;
    sc.globe.maximumScreenSpaceError = 1.6; // schärferes Gelände
    if ("verticalExaggeration" in sc) sc.verticalExaggeration = 1.5; // Berge etwas betonen
    sc.fog.enabled = true; sc.fog.density = 2.2e-4;
    if (sc.skyAtmosphere) sc.skyAtmosphere.show = true;
    sc.globe.showGroundAtmosphere = true;
    sc.screenSpaceCameraController.enableInputs = false; // Steuerung per Stimme (zoom/dreh)
    // Wasser in Bewegung
    try {
      const start = performance.now();
      K3.wasser = sc.postProcessStages.add(new C.PostProcessStage({ fragmentShader: K3_WASSER, uniforms: { zeit: () => (performance.now() - start) / 1000 } }));
    } catch (e) { console.warn("Wasser:", e); }
    viewer.useDefaultRenderLoop = false;
    K3.viewer = viewer; K3.C = C;
    return K3;
  })().catch((e) => { K3.fehler = String(e && e.message || e); K3.laden = null; K3.kaputt = Date.now(); return null; });
  return K3.laden;
}

// Ort-Markierung: schwebende Glas-Nadel (wie eine Karten-Stecknadel), wippt leicht; am Boden zwei weiche Ringe und
// darüber das Etikett als Glas-Pille. Früher ein 3D-Pfeil aus Zylindern – varo fand ihn hässlich (2.1.2027).
const K3_NADEL = "data:image/svg+xml;charset=utf-8," + encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="120" height="150" viewBox="0 0 120 150">
<defs><linearGradient id="f" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#9fe6ff" stop-opacity=".95"/><stop offset=".55" stop-color="#3f8dff" stop-opacity=".88"/><stop offset="1" stop-color="#1b3f9e" stop-opacity=".92"/></linearGradient>
<linearGradient id="r" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".95"/><stop offset="1" stop-color="#fff" stop-opacity=".25"/></linearGradient>
<radialGradient id="g" cx=".35" cy=".28" r=".5"><stop offset="0" stop-color="#fff" stop-opacity=".7"/><stop offset="1" stop-color="#fff" stop-opacity="0"/></radialGradient>
<filter id="s" x="-40%" y="-40%" width="180%" height="180%"><feGaussianBlur stdDeviation="5"/></filter></defs>
<path d="M60 8C35 8 16 27 16 51c0 30 44 82 44 82s44-52 44-82C104 27 85 8 60 8z" fill="#3f8dff" opacity=".45" filter="url(#s)"/>
<path d="M60 8C35 8 16 27 16 51c0 30 44 82 44 82s44-52 44-82C104 27 85 8 60 8z" fill="url(#f)" stroke="url(#r)" stroke-width="2.5"/>
<path d="M60 8C35 8 16 27 16 51c0 30 44 82 44 82s44-52 44-82C104 27 85 8 60 8z" fill="url(#g)"/>
<circle cx="60" cy="50" r="15" fill="#fff" fill-opacity=".92"/><circle cx="60" cy="50" r="7" fill="#2f6fe0"/></svg>`);
function k3Pfeil(ziel, groesse) {
  const { C, viewer } = K3;
  for (const e of K3.pfeil) viewer.entities.remove(e);
  K3.pfeil = [];
  const L = groesse;
  const farbe = C.Color.fromCssColorString("#7fc4ff");
  const boden = C.Cartesian3.fromDegrees(ziel.lon, ziel.lat);
  const oben = C.Cartesian3.fromDegrees(ziel.lon, ziel.lat, L * 0.03);
  const wippen = new C.CallbackProperty(() => new C.Cartesian2(0, -6 - Math.sin(performance.now() / 520) * 5), false);
  for (const versatz of [0, 0.5]) {
    const t = () => ((performance.now() / 2200) + versatz) % 1;
    const radius = new C.CallbackProperty(() => L * (0.12 + 0.5 * t()), false);
    K3.pfeil.push(viewer.entities.add({ position: boden, ellipse: { semiMajorAxis: radius, semiMinorAxis: radius,
      material: new C.ColorMaterialProperty(new C.CallbackProperty(() => farbe.withAlpha(0.38 * (1 - t()) ** 1.5), false)) } }));
  }
  K3.pfeil.push(viewer.entities.add({ position: oben,
    billboard: { image: K3_NADEL, width: 46, height: 58, verticalOrigin: C.VerticalOrigin.BOTTOM, pixelOffset: wippen,
      heightReference: C.HeightReference.RELATIVE_TO_GROUND, disableDepthTestDistance: Number.POSITIVE_INFINITY } }));
  if (ziel.region) K3.pfeil.push(viewer.entities.add({ position: oben,
    label: { text: String(ziel.region), font: "600 15px 'Segoe UI', sans-serif", fillColor: C.Color.fromCssColorString("#f2f8ff"),
      showBackground: true, backgroundColor: C.Color.fromCssColorString("rgba(14,22,40,0.82)"), backgroundPadding: new C.Cartesian2(14, 8),
      pixelOffset: new C.Cartesian2(0, -78), verticalOrigin: C.VerticalOrigin.BOTTOM,
      heightReference: C.HeightReference.RELATIVE_TO_GROUND, disableDepthTestDistance: Number.POSITIVE_INFINITY } }));
}

function k3Weg(o) { for (const e of [o.e, o.linie]) if (e) K3.viewer.entities.remove(e); }
function k3Abgleich(map, liste, neu) {
  const { viewer } = K3;
  const da = new Set();
  for (const f of liste) {
    const id = f.kennung || f.name || f.mmsi || `${f.lat.toFixed(3)},${f.lon.toFixed(3)}`;
    da.add(id);
    const alt = map.get(id);
    if (alt) { alt.daten = f; continue; }
    map.set(id, neu(f, id));
  }
  for (const [id, o] of map) if (!da.has(id)) { k3Weg(o); map.delete(id); }
}

function k3Verkehr(flieger, t0, schiffe) {
  const { C, viewer } = K3;
  K3.t0 = t0;
  k3Abgleich(K3.flieger, flieger, (f, id) => {
    const o = { daten: f };
    const ort = () => {
      const d = o.daten || f, dt = Math.min(60, (performance.now() - K3.t0) / 1000);
      const km = (d.tempo || 0) * 1.852 / 3600 * dt, rad = (d.kurs || 0) * Math.PI / 180;
      const lat = d.lat + Math.cos(rad) * km / 111, lon = d.lon + Math.sin(rad) * km / (111 * Math.cos(d.lat * Math.PI / 180));
      return C.Cartesian3.fromDegrees(lon, lat, Math.max(300, (d.hoehe || 0) * 0.3048));
    };
    const e = viewer.entities.add({
      position: new C.CallbackPositionProperty(ort, false),
      billboard: { image: K3_FLIEGER, width: 30, height: 30, alignedAxis: C.Cartesian3.UNIT_Z,
        rotation: new C.CallbackProperty(() => -((o.daten || f).kurs || 0) * Math.PI / 180, false),
        scaleByDistance: new C.NearFarScalar(2e3, 1.3, 6e5, 0.5) },
      label: { text: new C.CallbackProperty(() => { const d = o.daten || f; return `${d.kennung || ""}${d.hoehe ? " · " + Math.round(d.hoehe / 100) * 100 + " ft" : ""}`; }, false),
        font: "600 11px 'Segoe UI', sans-serif", fillColor: C.Color.fromCssColorString("#bff4ff"), showBackground: true,
        backgroundColor: C.Color.fromCssColorString("rgba(4,14,20,0.7)"), pixelOffset: new C.Cartesian2(18, -14),
        horizontalOrigin: C.HorizontalOrigin.LEFT, distanceDisplayCondition: new C.DistanceDisplayCondition(0, 4e5) },
    });
    // dünne Linie zum Boden (wie im Flightradar-3D)
    o.linie = viewer.entities.add({ polyline: { positions: new C.CallbackProperty(() => { const p = ort(); const c = C.Cartographic.fromCartesian(p); return [p, C.Cartesian3.fromRadians(c.longitude, c.latitude, 0)]; }, false), width: 1, material: C.Color.fromCssColorString("rgba(160,240,255,0.35)") } });
    o.e = e;
    return o;
  });
  k3Abgleich(K3.schiffe, schiffe, (f) => ({ daten: f, e: viewer.entities.add({
    position: C.Cartesian3.fromDegrees(f.lon, f.lat),
    billboard: { image: K3_SCHIFF, width: 18, height: 22, alignedAxis: C.Cartesian3.UNIT_Z, rotation: -(f.kurs || 0) * Math.PI / 180, heightReference: C.HeightReference.CLAMP_TO_GROUND },
    label: { text: `${f.name || ""}${f.tempo ? " · " + f.tempo.toFixed(0) + " kn" : ""}`, font: "600 11px 'Segoe UI', sans-serif", fillColor: C.Color.fromCssColorString("#9ff3ff"),
      showBackground: true, backgroundColor: C.Color.fromCssColorString("rgba(4,14,20,0.7)"), pixelOffset: new C.Cartesian2(16, -12), horizontalOrigin: C.HorizontalOrigin.LEFT,
      heightReference: C.HeightReference.CLAMP_TO_GROUND, distanceDisplayCondition: new C.DistanceDisplayCondition(0, 2e5) },
  }) }));
}

// Kachelstufe → Kameraabstand (z 17 ≈ ein paar Hundert Meter, z 7 ≈ Region)
const k3Abstand = (z) => 4.2e7 / Math.pow(2, z) * 1.5;

/**
 * Pro Bild aus drawGlobe: true = die 3D-Ansicht zeigt gerade (dann keine 2D-Karte malen).
 * a = Abtauch-Stärke 0..1, ziel {lat, lon, region}, o {z, dreh, flieger, t0, schiffe}
 */
function k3Rahmen(a, ziel, o) {
  if (K3.aus || K3.kaputt && Date.now() - K3.kaputt < 300000) return false;
  if (!K3.viewer) { k3Bauen(); return false; }
  const { C, viewer } = K3;
  if (!K3.sichtbar) { K3.sichtbar = true; K3.el.classList.add("an"); viewer.resize(); }
  K3.el.style.opacity = String(Math.min(1, a * 1.25));
  const jetzt = performance.now(), dt = K3.letzt ? Math.min(0.1, (jetzt - K3.letzt) / 1000) : 0;
  K3.letzt = jetzt;
  const neu = !K3.ziel || Math.abs(K3.ziel.lat - ziel.lat) + Math.abs(K3.ziel.lon - ziel.lon) > 1e-5;
  const abstand = k3Abstand(o.z);
  if (neu) {
    K3.ziel = { ...ziel }; K3.zielH = 0; K3.flugStart = jetzt; K3.heading = 0;
    k3Pfeil(K3.ziel, Math.max(60, abstand * 0.18));
    const zh = K3.ziel;
    C.sampleTerrainMostDetailed(viewer.terrainProvider, [C.Cartographic.fromDegrees(ziel.lon, ziel.lat)])
      .then((r) => { if (K3.ziel === zh && r && r[0] && Number.isFinite(r[0].height)) K3.zielH = r[0].height * (viewer.scene.verticalExaggeration || 1); }).catch(() => {});
  }
  if (o.flieger || o.schiffe) k3Verkehr(o.flieger || [], o.t0 || jetzt, o.schiffe || []);
  // Kamera: aus großer Höhe einschweben, dann langsam um den Ort kreisen (zeigt die Berge in 3D)
  const f = Math.min(1, (jetzt - K3.flugStart) / 3200), e = 1 - Math.pow(1 - f, 3);
  K3.heading += dt * 0.06;
  const range = abstand * (1 + 9 * (1 - e));
  const neigung = -(62 - 30 * e) * Math.PI / 180; // erst steil von oben, dann schräg
  const mitte = C.Cartesian3.fromDegrees(K3.ziel.lon, K3.ziel.lat, K3.zielH);
  viewer.camera.lookAt(mitte, new C.HeadingPitchRange(K3.heading + (o.dreh || 0) * Math.PI / 180, neigung, range));
  viewer.render();
  return true;
}

function k3Aus() {
  if (!K3.sichtbar) return;
  K3.sichtbar = false; K3.ziel = null; K3.letzt = 0;
  if (K3.el) { K3.el.classList.remove("an"); K3.el.style.opacity = "0"; }
  if (K3.viewer) {
    try { K3.viewer.camera.lookAtTransform(K3.C.Matrix4.IDENTITY); } catch {}
    for (const [, o] of K3.flieger) k3Weg(o);
    for (const [, o] of K3.schiffe) k3Weg(o);
    K3.flieger.clear(); K3.schiffe.clear();
  }
}

window.ck3d = { rahmen: k3Rahmen, aus: k3Aus, zustand: () => ({ bereit: !!K3.viewer, fehler: K3.fehler }) };
