<?php

namespace Cases;

use NumberFormatter;

class NumberFormatterParse
{
    public function run()
    {
        $out = [];
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        foreach (['1,234.5', '1234', '-12.5', 'abc', '12abc', ' 12', '1e3', '1.5E3', '', '.5', '1,2,3', '99999999999999999999', '9223372036854775807', '2147483648', '-2147483649', '5-', '0x10', '1,234,567.891', '12,34', '1.'] as $s) {
            $row = [];
            foreach ([NumberFormatter::TYPE_INT32, NumberFormatter::TYPE_INT64, NumberFormatter::TYPE_DOUBLE] as $type) {
                $row[] = [$d->parse($s, $type), $d->getErrorCode(), $d->getErrorMessage()];
            }
            $out['parse:' . $s] = $row;
        }
        $p = new NumberFormatter('en_US', NumberFormatter::PERCENT);
        $out['percent'] = [$p->parse('26%'), $p->parse('26'), $p->parse('26.5%'), $p->parse('-5%')];
        $de = new NumberFormatter('de_DE', NumberFormatter::DECIMAL);
        $out['de'] = [$de->parse('1.234,5'), $de->parse('1,234.5'), $de->parse('1234,5')];
        $fr = new NumberFormatter('fr_FR', NumberFormatter::DECIMAL);
        $out['fr'] = [$fr->parse("1\u{202f}234,5"), $fr->parse('12,5')];
        $c = new NumberFormatter('en_US', NumberFormatter::CURRENCY);
        foreach (['$1,234.50', '1234.5 USD', 'USD 5', '€5.00', '-$5', '($5)', '5', 'xyz', '£7.25', '¥100'] as $s) {
            $currency = 'unset';
            $position = 0;
            $r = numfmt_parse_currency($c, $s, $currency, $position);
            $out['cur:' . $s] = [$r, $currency, $r === false ? null : $position, $c->getErrorCode(), $c->getErrorMessage(), $c->parseCurrency($s, $ignored)];
        }
        $dec = new NumberFormatter('de_DE', NumberFormatter::CURRENCY);
        foreach (["1.234,50\u{a0}€", "5,00\u{a0}$", '5,00 €'] as $s) {
            $currency = '';
            $out['decur:' . $s] = [numfmt_parse_currency($dec, $s, $currency), $currency];
        }
        $position = 3;
        $out['offset'] = [numfmt_parse($d, 'xx12.5yy', NumberFormatter::TYPE_DOUBLE, $position), $position];
        $position = 2;
        $out['offset'][] = [numfmt_parse($d, 'xx12.5yy', NumberFormatter::TYPE_DOUBLE, $position), $position];
        $out['type'] = [];
        try {
            $d->parse('1', NumberFormatter::TYPE_DEFAULT);
        } catch (\Throwable $e) {
            $out['type'] = [get_class($e), $e->getMessage()];
        }
        return $out;
    }
}
