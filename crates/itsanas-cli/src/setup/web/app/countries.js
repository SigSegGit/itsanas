  // The countries of the copies kept by others, for the account, and the one
  // this machine says it is in: part of the card of the copies (/api/copies).
  const europeanUnion = ('AT BE BG CY CZ DE DK EE ES FI FR GR HR HU IE IT LT LU LV MT NL PL PT ' +
    'RO SE SI SK').split(' ');
  // Most countries named one by one in the sentence that sums the choice up.
  const countriesNamed = 8;
  let everyCountry = [];
  let countriesIn = new Set();
  let shownPlaces = {};

  // A flag is the two letters of the country in a block of their own; where
  // the system draws no flags, it shows the letters.
  function flag(code) {
    return code.replace(/[A-Z]/g, function (c) { return String.fromCodePoint(0x1F1E6 + c.charCodeAt(0) - 65); });
  }
  let regionNames = { lang: '', of: null };
  function countryName(code) {
    const lang = document.documentElement.lang || 'en';
    if (regionNames.lang !== lang) {
      let names = null;
      try { names = new Intl.DisplayNames([lang], { type: 'region' }); } catch (e) { /* the letters, then */ }
      regionNames = { lang: lang, of: names };
    }
    return (regionNames.of && regionNames.of.of(code)) || code;
  }
  function country(code) { return flag(code) + '\u00a0' + countryName(code); }
  function byName(codes) {
    return codes.slice().sort(function (a, b) { return countryName(a).localeCompare(countryName(b), document.documentElement.lang); });
  }
  function plain(text) { return text.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase(); }

  // The choice in a few words, however long the list.
  function countriesSummary() {
    const out = everyCountry.filter(function (code) { return !countriesIn.has(code); });
    const listed = function (codes) { return byName(codes).map(country).join(', '); };
    if (!out.length) { return t('Anywhere in the world.'); }
    if (!countriesIn.size) { return t('No country chosen: choose at least one.'); }
    if (countriesIn.size <= countriesNamed) { return t('Only in: {list}.').replace('{list}', listed(Array.from(countriesIn))); }
    if (out.length <= countriesNamed) { return t('Anywhere but in: {list}.').replace('{list}', listed(out)); }
    return t('In {count} countries of {all}.').replace('{count}', countriesIn.size).replace('{all}', everyCountry.length);
  }
  function showCountriesChosen() {
    let words = countriesSummary();
    if ($('st-countries-apart').checked && countriesIn.size === 1) {
      words += ' ' + t('With one country and never two copies in it, others keep a single copy.');
    }
    $('st-countries-now').textContent = words;
  }
  function countriesListed() {
    return Array.from($('st-countries-list').children).filter(function (row) { return !row.hidden; });
  }
  function filterCountries() {
    const typed = plain($('st-countries-search').value.trim());
    let left = 0;
    Array.from($('st-countries-list').children).forEach(function (row) {
      const code = row.dataset.code;
      const found = !typed || plain(countryName(code)).includes(typed) || code.toLowerCase() === typed;
      row.hidden = !found;
      left += found ? 1 : 0;
    });
    $('st-countries-found').textContent = typed ? t('{count} found').replace('{count}', left) : '';
  }
  function tickCountries() {
    Array.from($('st-countries-list').children).forEach(function (row) {
      row.querySelector('input').checked = countriesIn.has(row.dataset.code);
    });
    showCountriesChosen();
  }
  function drawCountries() {
    const list = $('st-countries-list');
    list.textContent = '';
    byName(everyCountry).forEach(function (code) {
      const row = document.createElement('label');
      row.dataset.code = code;
      const box = document.createElement('input');
      box.type = 'checkbox';
      box.addEventListener('change', function () {
        if (box.checked) { countriesIn.add(code); } else { countriesIn.delete(code); }
        showCountriesChosen();
      });
      row.appendChild(box);
      row.appendChild(document.createTextNode(' ' + country(code)));
      list.appendChild(row);
    });
    filterCountries();
    tickCountries();
  }
  // Both work on what the search shows, or on all of it.
  function setCountries(wanted) {
    countriesListed().forEach(function (row) {
      if (wanted) { countriesIn.add(row.dataset.code); } else { countriesIn.delete(row.dataset.code); }
    });
    tickCountries();
  }
  function onlyEuropeanUnion() {
    countriesIn = new Set(europeanUnion);
    tickCountries();
  }
  function openCountries() {
    const box = $('st-countries-box');
    box.hidden = !box.hidden;
    $('st-countries-pick').setAttribute('aria-expanded', String(!box.hidden));
    if (!box.hidden) { drawCountries(); $('st-countries-search').focus(); }
  }

  function drawHere(places) {
    const select = $('st-country');
    select.textContent = '';
    const add = function (value, text) {
      const option = document.createElement('option');
      option.value = value;
      option.textContent = text;
      select.appendChild(option);
    };
    add('auto', t('The one of its clock'));
    add('off', t('Say nothing'));
    byName(everyCountry).forEach(function (code) { add(code, country(code)); });
    select.value = places.country;
    let words = '';
    if (places.said) {
      words = t('It says: {country}.').replace('{country}', country(places.said));
      if (places.seen && places.seen !== places.said) {
        words += ' ' + t('Its address is seen in: {country}. Behind a VPN that is normal, but some accounts will not use it.')
          .replace('{country}', country(places.seen));
      }
    } else if (places.country === 'auto') {
      words = places.clock && places.seen
        ? t('Not determined: its clock is that of {clock}, its address is seen in {seen}. Choose the country yourself.')
          .replace('{clock}', country(places.clock)).replace('{seen}', country(places.seen))
        : t('Not determined: its clock names no single country. Choose it yourself.');
    }
    $('st-country-said').textContent = words;
  }
  function showCountries(places) {
    shownPlaces = places;
    everyCountry = places.every;
    countriesIn = new Set(places.countries || places.every);
    $('st-countries-apart').checked = places.apart;
    $('st-countries-sure').value = places.sure;
    $('st-countries-met').textContent = !places.open && places.hostsKnown
      ? t('{count} of the {all} machines known qualify, in {countries} countries.').replace('{count}', places.hostsAllowed)
        .replace('{all}', places.hostsKnown).replace('{countries}', places.hostsCountries) : '';
    drawHere(places);
    if ($('st-countries-box').hidden) { showCountriesChosen(); } else { drawCountries(); }
  }
  // What the card sends with the rest of it.
  function placesForm(form) {
    form.countries = countriesIn.size === everyCountry.length ? 'anywhere' : Array.from(countriesIn).join(',');
    form.apart = $('st-countries-apart').checked ? 'on' : 'off';
    form.sure = $('st-countries-sure').value;
    form.country = $('st-country').value;
  }
  // One button each: this machine's country, or none in particular.
  function onlyMine() {
    const chosen = $('st-country').value;
    const mine = chosen.length === 2 ? chosen : (chosen === 'auto' && shownPlaces.said);
    if (!mine) {
      $('st-country-said').textContent = t('Choose the country of this machine here first.');
      $('st-country').focus();
      return;
    }
    countriesIn = new Set([mine]);
    tickCountries();
    saveCopies();
  }
  function anywhere() {
    countriesIn = new Set(everyCountry);
    tickCountries();
    saveCopies();
  }
