<?php

namespace Cases;

use NumberFormatter;

class NumberFormatterSpell
{
    public function run()
    {
        $out = [];
        $negativeZero = 0.0 * -1;
        $numbers = [0, 1, 2, 3, 10, 11, 12, 13, 19, 20, 21, 30, 39, 40, 99, 100, 101, 110, 120, 199, 200, 999, 1000, 1001, 1100, 1234, 2000, 10000, 12345, 100000, 123456, 1000000, 1000001, 21000000, 1234567890, 1000000000000, 987654321012345, -1, -42, 0.5, 1.5, 0.256, 3.14, -2.5, 123456789012345678, $negativeZero, NAN, INF, -INF, 1.0E-5, 100.00001, 0.999, 1.95, 22.5, 11.5, 3.7, -0.5, 1234.567];
        foreach (['en_US', 'en', 'en_GB'] as $locale) {
            $spell = new NumberFormatter($locale, NumberFormatter::SPELLOUT);
            $ordinal = new NumberFormatter($locale, NumberFormatter::ORDINAL);
            $words = new NumberFormatter($locale, NumberFormatter::SPELLOUT);
            $words->setTextAttribute(NumberFormatter::DEFAULT_RULESET, '%spellout-ordinal');
            $rows = [];
            foreach ($numbers as $n) {
                $rows[(string) $n] = [$spell->format($n), $ordinal->format($n), $words->format($n)];
            }
            $out[$locale] = $rows;
        }
        $spell = new NumberFormatter('en', NumberFormatter::SPELLOUT);
        $out['rules'] = [$spell->getTextAttribute(NumberFormatter::DEFAULT_RULESET), $spell->getErrorCode()];
        $ordinal = new NumberFormatter('en', NumberFormatter::ORDINAL);
        $out['ordinal_rules'] = [$ordinal->getTextAttribute(NumberFormatter::DEFAULT_RULESET)];
        return $out;
    }
}
