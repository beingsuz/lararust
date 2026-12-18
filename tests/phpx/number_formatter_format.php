<?php

namespace Cases;

use NumberFormatter;

class NumberFormatterFormat
{
    public function run()
    {
        $out = [];
        $negativeZero = 0.0 * -1;
        $numbers = [0, $negativeZero, 1, 1.5, 1234.5678, 0.0005, 0.0015, 2.5, 1e15, 1e20, 123456789012345678, PHP_INT_MAX, -1234567.891, 1e-7, 0.1 + 0.2, 1.005, '12.5', true];
        foreach (['en', 'en_US', 'en_GB', 'en_IN', 'de', 'de_CH', 'fr', 'nl', 'es', 'it', 'pt_BR', 'ja'] as $locale) {
            $f = new NumberFormatter($locale, NumberFormatter::DECIMAL);
            $row = [$f->getLocale()];
            foreach ($numbers as $n) {
                $row[] = $f->format($n);
            }
            $out[$locale] = $row;
        }
        $f = new NumberFormatter('en_US', NumberFormatter::DECIMAL);
        foreach ([1234.5678, 1e20, 123456789012345678, 1e15, $negativeZero, 12.9] as $n) {
            $out['types'][] = [$f->format($n, NumberFormatter::TYPE_INT32), $f->format($n, NumberFormatter::TYPE_INT64), $f->format($n, NumberFormatter::TYPE_DOUBLE)];
        }
        $out['special'] = [$f->format(NAN), $f->format(INF), $f->format(-INF)];
        return $out;
    }
}
