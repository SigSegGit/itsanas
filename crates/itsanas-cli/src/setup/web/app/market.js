  // Room for rent (/api/market): shown only where the network keeps accounts of
  // it. Every sum comes from the ledger, written as it says it.
  let marketRates = [];
  function number(amount, least, most) {
    return Number(amount).toLocaleString(document.documentElement.lang, { minimumFractionDigits: least, maximumFractionDigits: most });
  }
  function count(amount) { return number(amount, 0, 3); }
  function money(amount) { return number(amount, 2, 2); }
  function space(bytes) {
    return bytes < 1e12 ? t('{count} GB').replace('{count}', number(bytes / 1e9, 0, 0))
      : t('{count} TB').replace('{count}', number(bytes / 1e12, 0, 2));
  }
  function tokens(amount) { return t('{count} tokens').replace('{count}', count(amount)); }
  function marketRow(list, words, buttons) {
    const item = holdingLine(words);
    const line = document.createElement('div');
    line.className = 'controls';
    buttons.filter(Boolean).forEach(function (one) {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = one[0];
      button.onclick = function () { market(typeof one[1] === 'function' ? one[1]() : one[1]); };
      line.appendChild(button);
    });
    if (line.firstChild) { item.appendChild(line); }
    list.appendChild(item);
    return item;
  }
  function marketList(id, rows, none, draw) {
    const list = $(id);
    list.textContent = '';
    rows.forEach(function (row) { draw(list, row); });
    if (!rows.length && none) { list.appendChild(holdingLine([none])); }
  }
  function until(unix) {
    return t('until {when}').replace('{when}', new Date(unix * 1000).toLocaleDateString());
  }
  function hour(unix) { return new Date(unix * 1000).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' }); }
  function untilHour(unix) { return t('until {when}').replace('{when}', hour(unix)); }
  // What this account's own looks at the room it rents came to.
  function lookedAt(looked) {
    if (!looked) { return []; }
    const words = [looked.passed ? t('{size} found there on {when}').replace('{size}', space(looked.held)).replace('{when}', hour(looked.passed))
      : t('not looked at yet')];
    if (looked.failed) { words.push(t('failed since')); }
    if (looked.missed) { words.push(t('days this computer has not reached it: {count}').replace('{count}', looked.missed)); }
    return words;
  }
  function perMonth(price) { return t('{price} for 1 TB a month').replace('{price}', tokens(price)); }
  function where(code) { return code ? country(code) : t('country not said'); }
  function share(perMille) { return number(perMille / 10, 0, 1); }
  // What the leases of who offers or wants room came to.
  function known(record) {
    if (!record) { return []; }
    return [['kept', '{count} months kept for others'], ['rented', '{count} months rented'],
      ['left', '{count} leases left early'], ['failed', '{count} leases failed']]
      .filter(function (one) { return record[one[0]] > 0; })
      .map(function (one) { return t(one[1]).replace('{count}', record[one[0]]); });
  }
  function goesOn() { return String($('st-market-renews').checked); }

  function showAccount(reply) {
    $('st-market-rehearsal').hidden = !reply.rehearsal;
    $('st-market-account').textContent = t('{free} on the account, about {worth} €')
      .replace('{free}', tokens(reply.free)).replace('{worth}', money(reply.worth));
    const more = [];
    const add = function (amount, words) { if (amount !== '0') { more.push(t(words).replace('{count}', tokens(amount))); } };
    add(reply.held, '{count} set aside for what you rent');
    add(reply.waiting, '{count} at stake for what you keep, yours again as time goes by');
    add(reply.leaving, '{count} sold, being paid out');
    $('st-market-more').textContent = more.join(' \u00b7 ');
    marketRates = reply.rates;
    showWorth();
    $('st-market-terms').textContent = [t('{share} % of what is earned stays with the network. Tokens are sold back from {least}.')
      .replace('{share}', reply.commission / 10).replace('{least}', count(reply.least)),
    t('You keep to a price and a time. If you stop before the end agreed, or lose what you keep, what is at stake pays for the machine that takes over, and until that date you can offer nothing at a higher price.'),
    reply.usual === null ? '' : t('Reference price of a place: {price}, before the network’s share. Under it, or for a lot of room, what is at stake is taken from your account.').replace('{price}', perMonth(reply.usual)),
    reply.cap === null ? '' : t('A lease of yours ended before its time: until it was to end, {price} at most.').replace('{price}', perMonth(reply.cap))].filter(Boolean).join(' ');
    $('st-market-supply').textContent = t('Tokens in all: {supply}. Behind them: {eur} € and {usd} $.')
      .replace('{supply}', count(reply.supply)).replace('{eur}', money(reply.reserve.EUR)).replace('{usd}', money(reply.reserve.USD));
  }
  // What the amounts typed come to, before a button is pressed.
  function showWorth() {
    const rate = marketRates.find(function (one) { return one.code === $('st-market-currency').value; });
    if (!rate) { return; }
    const read = function (id) { return Number($(id).value.replace(',', '.')); };
    const paid = read('st-market-amount');
    const sold = read('st-market-sold');
    const words = [t('1 000 tokens: bought {sell} {code}, sold back {buy} {code}.').replaceAll('{code}', rate.code)
      .replace('{sell}', money(rate.sell / 1000)).replace('{buy}', money(rate.buy / 1000))];
    if (paid > 0) { words.push(money(paid) + ' ' + rate.code + ' \u2192 ' + tokens(Math.floor(paid * 1e6 / rate.sell))); }
    if (sold > 0) { words.push(tokens(sold) + ' \u2192 ' + money(Math.floor(sold * rate.buy / 1e4) / 100) + ' ' + rate.code); }
    $('st-market-worth').textContent = words.join(' ');
  }
  function lasts(row) {
    if (!row.runs && row.looks) { return [t('No copy at present: other machines are looked for within your price, and what is not served is given back.')]; }
    if (!row.runs) { return [row.closed ? t('settled') : t('ended, settled within days')]; }
    return [until(row.until), row.renews ? t('then goes on') : t('then stops')];
  }
  function endings(row, wished) {
    return [row.runs && [wished ? t('Stop at the end') : t('Let it go on'), { action: 'renew', id: row.id, renews: String(!wished) }],
      (row.runs || row.looks) && [t('End it now'), { action: 'end', id: row.id }]];
  }
  // All copies of the same are one line and one price, and each a line under it.
  function showLeases(reply) {
    marketList('st-market-leases', reply.rents, t('Nothing rented yet.'), function (list, row) {
      const words = [space(row.bytes), row.missing ? t('Copies there: {there} of {count}').replace('{there}', row.copies - row.missing).replace('{count}', row.copies)
        : t('{count} copies').replace('{count}', row.copies), t('{price} a month').replace('{price}', tokens(row.month)),
        t('{price} paid').replace('{price}', tokens(row.paid))].concat(lasts(row));
      const item = marketRow(list, words, endings(row, row.wished).concat([row.next !== null &&
        [t('Go on at {price} a month').replace('{price}', tokens(row.next)), { action: 'renew', id: row.id, renews: 'true', amount: row.next }]]));
      const places = document.createElement('ul');
      row.places.forEach(function (one, at) {
        places.appendChild(holdingLine([t('Copy {count}').replace('{count}', at + 1)].concat(lookedAt(one))));
      });
      if (row.runs && row.missing) {
        places.appendChild(holdingLine([row.looks ? t('A copy is missing: another machine is looked for within your price. What is not served is given back.')
          : t('A copy is missing: rent again to have them all.')]));
      }
      if (row.stops) { places.appendChild(holdingLine([t('Machines that stop then: {count}. Others are looked for within your price.').replace('{count}', row.stops)])); }
      if (row.next !== null) { places.appendChild(holdingLine([t('Your price does not change until then. After, the machines there now cost {price} a month: without your word, the copies within your price go on, and another is looked for.').replace('{price}', tokens(row.next))])); }
      if (places.firstChild) { item.appendChild(places); }
    });
    marketList('st-market-kept', reply.leases, t('Nothing kept for others yet.'), function (list, row) {
      marketRow(list, [space(row.bytes), t('{price} a month').replace('{price}', tokens(row.month)), t('{price} paid').replace('{price}', tokens(row.paid)),
        t('{price} at stake').replace('{price}', tokens(row.stake))].concat(lasts(row)), endings(row, row.wished));
    });
  }
  // Where the copies would be: `2 copies: France, Portugal`.
  function inPlaces(places) {
    return t('{count} copies: {places}').replace('{count}', places.length)
      .replace('{places}', places.map(function (one) { return where(one.country); }).join(', '));
  }
  function askPrice(more) {
    market(Object.assign({ action: 'quote', gb: $('st-market-gb').value, time: $('st-market-months').value }, more));
  }
  function showQuote(row) {
    marketList('st-market-quote', row ? [row] : [], '', function (list, row) {
      marketRow(list, [space(row.bytes), inPlaces(row.places),
        t('{price} in all for {count} months').replace('{price}', tokens(row.total)).replace('{count}', row.months)],
      [[t('Rent'), function () {
        return { action: 'take', id: row.id, bytes: String(row.bytes), time: String(row.months), amount: row.total, renews: goesOn() };
      }]]);
    });
  }
  function showRoom(reply) {
    $('st-market-how').textContent = t('The same room is taken on {count} machines at once, of different people: your copies are on each. It is all yours from the first, at the price agreed, whatever you put in it. Nothing is paid for the time a machine is away. If one fails, another is looked for at its cost, not yours.').replace('{count}', reply.copies);
    showQuote(reply.quote);
    marketList('st-market-plans', reply.plans, t('None of these sizes is free at the moment: ask for a smaller one below.'), function (list, row) {
      const take = function (months, amount) {
        return function () { return { action: 'take', bytes: String(row.bytes), time: months, amount: amount, renews: goesOn() }; };
      };
      marketRow(list, [space(row.bytes), inPlaces(row.places)], [
        [t('{price} a month').replace('{price}', tokens(row.month)), take('1', row.month)],
        row.year !== null && [t('A year at {price} a month').replace('{price}', tokens(row.year)), take('12', row.ahead)]]);
    });
    marketList('st-market-others', reply.others, t('Nobody offers any at the moment.'), function (list, row) {
      const words = [space(row.left),
        row.found === null ? t('not measured yet') : t('on {share} % of the time').replace('{share}', share(row.found)),
        // Under a month, a day more or less says nothing.
        ...(row.days < 30 ? [] : [(row.missed
          ? t('missed a call on {missed} of {days} days')
          : t('never missed a call in {days} days')).replace('{missed}', row.missed).replace('{days}', row.days)]),
        where(row.country), until(row.until)].concat(known(row.record));
      if (!row.allowed) { words.push(t('outside the countries of your copies')); }
      marketRow(list, words, [row.allowed && [t('Have this one among them'), function () {
        return { action: 'quote', id: row.id, gb: $('st-market-gb').value, time: $('st-market-months').value };
      }]]);
    });
    marketList('st-market-offers', reply.offers, t('Nothing offered yet.'), function (list, row) {
      const words = [space(row.bytes), row.price === null ? t('at the prices of the house') : perMonth(row.price),
        t('{size} rented').replace('{size}', space(row.rented)),
        row.here ? t('on this machine') : t('on another machine'), row.open ? until(row.until) : t('ended')];
      if (row.open && row.lacks !== null) { words.push(t('not all of it can be rented: {count} more are needed on your account').replace('{count}', tokens(row.lacks))); }
      marketRow(list, words, [row.open && [t('Withdraw'), { action: 'withdraw', id: row.id }]]);
    });
  }
  function wantWords(row) {
    const words = [space(row.bytes), t('{count} copies').replace('{count}', row.copies), t('{count} months').replace('{count}', row.months),
      t('at most {price}').replace('{price}', perMonth(row.ceiling)), untilHour(row.closes)];
    if (row.leading) { words.push(t('yours at {price} so far').replace('{price}', tokens(row.best))); }
    else { words.push(row.bids ? t('Members found so far: {bids} of {count}').replace('{bids}', row.bids).replace('{count}', row.copies) : t('no bid yet')); }
    if (row.least) { words.push(t('on at least {share} % of the time').replace('{share}', share(row.least))); }
    if (row.countries.length) {
      words.push(row.countries.length > countriesNamed ? t('{count} countries').replace('{count}', row.countries.length)
        : byName(row.countries).map(country).join(', '));
    }
    return words.concat(known(row.record));
  }
  function showWants(reply) {
    marketList('st-market-wants', reply.wants, '', function (list, row) {
      marketRow(list, wantWords(row), [row.mine && !row.bids && [t('Withdraw'), { action: 'withdraw', id: row.id }]]);
    });
    marketList('st-market-wanted', reply.wanted, t('Nobody asks for any at the moment.'), function (list, row) {
      const item = marketRow(list, wantWords(row), []);
      if (row.leading || row.under === null) { return; }
      const price = document.createElement('input');
      price.inputMode = 'decimal';
      price.className = 'short';
      price.value = row.under;
      price.setAttribute('aria-label', t('Your price, in tokens for 1 TB a month'));
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = t('Bid');
      button.onclick = function () { market({ action: 'bid', id: row.id, amount: price.value }); };
      const line = document.createElement('div');
      line.className = 'controls';
      line.append(price, button);
      item.appendChild(line);
    });
  }
  function showMarket(reply) {
    $('st-market').hidden = !reply.there;
    if (!reply.there) { return; }
    showAccount(reply);
    showLeases(reply);
    showRoom(reply);
    showWants(reply);
    marketList('st-market-moves', reply.moves, t('Nothing yet.'), function (list, row) {
      marketRow(list, [new Date(row.at * 1000).toLocaleDateString(), t(row.what), (row.comes ? '+' : '\u2212') + tokens(row.amount)], []);
    });
  }
  async function market(form) {
    const line = $('st-market-said');
    const done = busy(line);
    let reply;
    try { reply = await api(form ? 'POST' : 'GET', '/api/market', form); } catch (e) { done(); line.textContent = e.message; return; }
    done();
    showMarket(reply);
    line.textContent = t(reply.said || '');
    // What it costs is agreed to before, not found out after.
    if (reply.ask && window.confirm(t(reply.ask.words).replace('{count}', tokens(reply.ask.count || '0'))
      .replace('{when}', new Date((reply.ask.when || 0) * 1000).toLocaleDateString()))) {
      await market(Object.assign({}, form, { sure: 'true' }));
    }
  }
  function offerRoom() {
    market({ action: 'offer', gb: $('st-market-offer-gb').value, amount: $('st-market-price').value });
  }
  function askForRoom() {
    market({ action: 'want', gb: $('st-market-gb').value, time: $('st-market-months').value,
      amount: $('st-market-ceiling').value, renews: goesOn() });
  }
  function payIn() { market({ action: 'buy', amount: $('st-market-amount').value, currency: $('st-market-currency').value }); }
  function cashOut() { market({ action: 'sell', amount: $('st-market-sold').value, currency: $('st-market-currency').value }); }
