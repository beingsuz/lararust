<?php

namespace Cases;

use NumberFormatter;

class NumberFormatterAttrs
{
    public function run()
    {
        $out = [];
        $f = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $attrs = [];
        foreach ([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 15, 19, 0, 14, 16] as $a) {
            $attrs[$a] = $f->getAttribute($a);
        }
        $out['defaults'] = $attrs;
        $out['text'] = [$f->getTextAttribute(0), $f->getTextAttribute(1), $f->getTextAttribute(2), $f->getTextAttribute(3), $f->getTextAttribute(4), $f->getTextAttribute(5), $f->getTextAttribute(6)];
        $symbols = [];
        foreach (range(0, 17) as $s) {
            $symbols[$s] = $f->getSymbol($s);
        }
        $out['symbols'] = $symbols;
        $out['pattern'] = $f->getPattern();

        foreach ([0, 1, 2, 3, 4, 5, 6, 8] as $mode) {
            $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
            $d->setAttribute(NumberFormatter::MAX_FRACTION_DIGITS, 0);
            $d->setAttribute(NumberFormatter::ROUNDING_MODE, $mode);
            $row = [];
            foreach ([0.5, 1.5, 2.5, -0.5, -1.5, -2.5, 1.1, -1.1, 2.6, -2.6] as $n) {
                $row[] = $d->format($n);
            }
            $out['round' . $mode] = $row;
        }

        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $d->setAttribute(NumberFormatter::GROUPING_USED, 0);
        $out['nogroup'] = $d->format(1234567.891);
        $d->setAttribute(NumberFormatter::GROUPING_USED, 1);
        $d->setAttribute(NumberFormatter::GROUPING_SIZE, 2);
        $out['group2'] = $d->format(1234567.891);
        $d->setAttribute(NumberFormatter::SECONDARY_GROUPING_SIZE, 3);
        $out['group23'] = $d->format(1234567.891);
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $d->setAttribute(NumberFormatter::MIN_INTEGER_DIGITS, 5);
        $out['minint'] = [$d->format(12.5), $d->getAttribute(NumberFormatter::MIN_INTEGER_DIGITS)];
        $d->setAttribute(NumberFormatter::MAX_INTEGER_DIGITS, 2);
        $out['maxint'] = $d->format(12345.5);
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $d->setAttribute(NumberFormatter::DECIMAL_ALWAYS_SHOWN, 1);
        $out['always'] = [$d->format(12), $d->format(12.5)];
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $d->setAttribute(NumberFormatter::MULTIPLIER, 100);
        $out['mult'] = [$d->format(12.5), $d->getAttribute(NumberFormatter::MULTIPLIER)];
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $out['fraction'] = [];
        foreach ([[7, 2], [6, 2], [8, 3], [6, 0], [7, 4]] as [$attr, $value]) {
            $d->setAttribute($attr, $value);
            $out['fraction'][] = [$d->format(1234.5), $d->format(0.123456), $d->getAttribute(6), $d->getAttribute(7)];
        }

        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $out['affix'] = [$d->setTextAttribute(0, '+'), $d->setTextAttribute(2, 'neg'), $d->setTextAttribute(1, 'P'), $d->setTextAttribute(3, 'N'), $d->format(5), $d->format(-5), $d->getTextAttribute(2), $d->getPattern()];
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $d->setSymbol(0, '#');
        $d->setSymbol(1, '_');
        $d->setSymbol(6, 'M');
        $out['symset'] = [$d->format(-1234.5), $d->getSymbol(0), $d->getPattern()];

        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $out['setpattern'] = [$d->setPattern('#,##0.0#;(#)'), $d->format(1234.567), $d->format(-5), $d->getPattern(), $d->getAttribute(6), $d->getAttribute(7)];
        foreach (['0.00', '#.##', '000', '#,###', '#,##,##0.###', '$#0.00', '# "x"', "#' %'", '0.00%', '0.0‰', '¤#,##0.00', '¤¤ #', '0.###E0', '00.0E00', '+#;-#', '#.##E0'] as $p) {
            $d = new NumberFormatter('en_US', NumberFormatter::PATTERN_DECIMAL, $p);
            $out['pattern:' . $p] = [$d->format(-1234.5678), $d->format(0.5), $d->format(12), $d->getPattern(), $d->getErrorCode()];
        }

        $s = new NumberFormatter('en_US', NumberFormatter::SCIENTIFIC);
        $sci = [];
        foreach ([0, 1, 12345, 0.00012, 1 / 3, -5.5, 1e100, 123456789.123456789, 1e-300, 999.99] as $n) {
            $sci[] = $s->format($n);
        }
        $out['sci'] = $sci;
        $out['sci_pattern'] = $s->getPattern();

        $bad = [];
        $d = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        $bad[] = $d->setAttribute(999, 1);
        $bad[] = [$d->getErrorCode(), $d->getErrorMessage()];
        $bad[] = $d->getAttribute(999);
        $bad[] = $d->getErrorMessage();
        $bad[] = $d->setTextAttribute(999, 'x');
        $bad[] = $d->getErrorMessage();
        $bad[] = $d->getSymbol(999);
        $bad[] = $d->setSymbol(999, 'x');
        $bad[] = $d->getTextAttribute(999);
        $bad[] = $d->setPattern('bad##.##.#');
        $bad[] = [$d->getErrorCode(), $d->getErrorMessage()];
        $bad[] = $d->setAttribute(NumberFormatter::MAX_FRACTION_DIGITS, 2);
        $bad[] = [$d->getErrorCode(), $d->getErrorMessage()];
        $out['errors'] = $bad;
        foreach ([['xx', 1], ['en_US', 99], ['C', 1]] as [$locale, $style]) {
            try {
                new NumberFormatter($locale, $style);
                $out['ctor:' . $locale . $style] = 'ok';
            } catch (\Throwable $e) {
                $out['ctor:' . $locale . $style] = [get_class($e), $e->getMessage()];
            }
        }
        try {
            $f->format('abc');
        } catch (\Throwable $e) {
            $out['typeerror'] = [get_class($e), $e->getMessage()];
        }
        return $out;
    }
}
