<?php

namespace Cases;

use NumberFormatter;

class NumberFormatterCurrency
{
    public function run()
    {
        $out = [];
        $locales = ['en', 'en_US', 'en_GB', 'en_AU', 'en_CA', 'en_IN', 'de', 'de_DE', 'de_AT', 'de_CH', 'fr', 'fr_FR', 'fr_CA', 'nl', 'es', 'es_MX', 'it', 'pt', 'pt_BR', 'pt_PT', 'ja', 'ru', 'zh', 'ko', 'pl', 'sv'];
        $codes = ['USD', 'EUR', 'GBP', 'JPY', 'CAD', 'AUD', 'CHF', 'CNY', 'INR', 'KRW', 'BRL', 'MXN', 'KWD', 'SEK', 'XXX', 'usd', 'ABCD'];
        foreach ($locales as $locale) {
            $f = new NumberFormatter($locale, NumberFormatter::CURRENCY);
            $row = [$f->format(3), $f->getTextAttribute(NumberFormatter::CURRENCY_CODE), $f->getPattern()];
            foreach ($codes as $code) {
                $row[$code] = [$f->formatCurrency(1234.5, $code), $f->formatCurrency(-5, $code), $f->formatCurrency(0.005, $code)];
            }
            $out[$locale] = $row;
            $p = new NumberFormatter($locale, NumberFormatter::PERCENT);
            $out[$locale . '%'] = [$p->format(0.256), $p->format(-0.0001), $p->format(26.5), $p->format(1), $p->getPattern()];
            $a = new NumberFormatter($locale, NumberFormatter::CURRENCY_ACCOUNTING);
            $out[$locale . '~'] = [$a->formatCurrency(-12.5, 'USD'), $a->formatCurrency(12.5, 'EUR'), $a->getPattern()];
        }
        $f = new NumberFormatter('en_US', NumberFormatter::CURRENCY);
        $f->setAttribute(NumberFormatter::FRACTION_DIGITS, 3);
        $out['digits'] = [$f->formatCurrency(1.5, 'USD'), $f->formatCurrency(1.5, 'JPY'), $f->getAttribute(NumberFormatter::MIN_FRACTION_DIGITS)];
        $f = new NumberFormatter('en_US', NumberFormatter::CURRENCY);
        $f->setTextAttribute(NumberFormatter::CURRENCY_CODE, 'EUR');
        $out['code'] = [$f->format(5), $f->getSymbol(NumberFormatter::CURRENCY_SYMBOL), $f->getSymbol(NumberFormatter::INTL_CURRENCY_SYMBOL)];
        $f->setSymbol(NumberFormatter::CURRENCY_SYMBOL, 'X');
        $out['code'][] = $f->format(5);
        $out['code'][] = $f->formatCurrency(5, 'USD');
        return $out;
    }
}
