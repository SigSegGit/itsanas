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
    add(reply.waiting, '{count} yours once the leases end as agreed');
    add(reply.leaving, '{count} sold, being paid out');
    $('st-market-more').textContent = more.join(' \u00b7 ');
    marketRates = reply.rates;
    showWorth();
    $('st-market-terms').textContent = t('{share} % of what is earned stays with the network, and {caution} % waits until the lease ends: it is lost if you leave before. Tokens are sold back from {least}.')
      .replace('{share}', reply.commission / 10).replace('{caution}', reply.caution / 10).replace('{least}', count(reply.least));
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
  function showLeases(rows) {
    marketList('st-market-leases', rows, t('Nothing rented yet.'), function (list, row) {
      const words = [row.hosting ? t('You keep') : t('You rent'), space(row.bytes),
        t('{price} a month').replace('{price}', tokens(row.month)),
        t('{price} paid').replace('{price}', tokens(row.paid)),
        row.runs ? until(row.until) : row.closed ? t('settled') : t('ended, settled within days')];
      if (row.runs) {
        words.push(row.moves ? t('goes on elsewhere: this machine is not there enough') : row.renews ? t('then goes on') : t('then stops'));
      }
      marketRow(list, words.concat(lookedAt(row.looked)), [
        row.runs && [row.wished ? t('Stop at the end') : t('Let it go on'), { action: 'renew', id: row.id, renews: String(!row.wished) }],
        row.runs && [t('End it now'), { action: 'end', id: row.id }]]);
    });
  }
  function showRoom(reply) {
    $('st-market-how').textContent = t('The whole room is yours from the first, at the price agreed, whatever you put in it. Its machine is looked at all along: nothing is paid for the time it is away, and a rent that goes on looks for another machine when this one fails.');
    $('st-market-usual').textContent = reply.usual === null ? '' : t('The usual price at the moment: {price}.').replace('{price}', perMonth(reply.usual));
    $('st-market-house').hidden = !reply.plans.length;
    marketList('st-market-plans', reply.plans, '', function (list, row) {
      const take = function (months) {
        return { action: 'take', id: row.id, bytes: String(row.bytes), time: months, renews: goesOn() };
      };
      marketRow(list, [space(row.bytes), where(row.country)], [
        [t('{price} a month').replace('{price}', tokens(row.month)), take('1')],
        [t('A year at {price} a month').replace('{price}', tokens(row.year)), take('12')]]);
    });
    marketList('st-market-others', reply.others, t('Nobody offers any at the moment.'), function (list, row) {
      const words = [space(row.left), perMonth(row.price),
        row.found === null ? t('not measured yet') : t('on {share} % of the time').replace('{share}', share(row.found)),
        // Under a month, a day more or less says nothing.
        ...(row.days < 30 ? [] : [(row.missed
          ? t('missed a call on {missed} of {days} days')
          : t('never missed a call in {days} days')).replace('{missed}', row.missed).replace('{days}', row.days)]),
        where(row.country), until(row.until)].concat(known(row.record));
      if (!row.allowed) { words.push(t('outside the countries of your copies')); }
      marketRow(list, words, [row.allowed && [t('Rent'), function () {
        return { action: 'take', id: row.id, gb: $('st-market-gb').value, time: $('st-market-months').value, renews: goesOn() };
      }]]);
    });
    marketList('st-market-offers', reply.offers, t('Nothing offered yet.'), function (list, row) {
      const words = [space(row.bytes), row.price === null ? t('at the prices of the house') : perMonth(row.price),
        t('{size} rented').replace('{size}', space(row.rented)),
        row.here ? t('on this machine') : t('on another machine'), row.open ? until(row.until) : t('ended')];
      marketRow(list, words, [row.open && [t('Withdraw'), { action: 'withdraw', id: row.id }]]);
    });
  }
  function wantWords(row) {
    const words = [space(row.bytes), t('{count} months').replace('{count}', row.months),
      t('at most {price}').replace('{price}', perMonth(row.ceiling)), untilHour(row.closes)];
    if (row.leading) { words.push(t('yours at {price} so far').replace('{price}', tokens(row.best))); }
    else { words.push(row.best === null ? t('no bid yet') : t('{price} so far').replace('{price}', tokens(row.best))); }
    if (row.least) { words.push(t('on at least {share} % of the time').replace('{share}', share(row.least))); }
    if (row.countries.length) {
      words.push(row.countries.length > countriesNamed ? t('{count} countries').replace('{count}', row.countries.length)
        : byName(row.countries).map(country).join(', '));
    }
    return words.concat(known(row.record));
  }
  function showWants(reply) {
    marketList('st-market-wants', reply.wants, '', function (list, row) {
      marketRow(list, wantWords(row), [row.mine && row.best === null && [t('Withdraw'), { action: 'withdraw', id: row.id }]]);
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
    showLeases(reply.leases);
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
