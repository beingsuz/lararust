<?php

namespace Cases;

use Locale;
use NumberFormatter;

class SubFormatter extends NumberFormatter
{
}

class NumberFormatterLocale
{
    public function run()
    {
        $out = [];
        Locale::setDefault('en_US');
        foreach (['en_US', 'en-us', 'de_DE.UTF-8', 'zh-Hans-CN', 'pt_br', 'EN', 'xx', 'en_US_POSIX', '', 'sr_Latn_RS', 'de-CH-1996'] as $l) {
            $out['loc:' . $l] = [Locale::canonicalize($l), Locale::getPrimaryLanguage($l), Locale::getRegion($l), Locale::getScript($l), Locale::parseLocale($l), locale_canonicalize($l)];
        }
        $out['compose'] = [Locale::composeLocale(['language' => 'en', 'region' => 'US']), Locale::composeLocale(['language' => 'zh', 'script' => 'Hans', 'region' => 'CN']), Locale::composeLocale(['language' => 'en', 'variant0' => 'posix'])];
        $out['accept'] = [Locale::acceptFromHttp('de-DE,de;q=0.9,en;q=0.8'), Locale::acceptFromHttp('en-GB;q=0.5, fr;q=0.8'), Locale::acceptFromHttp('')];
        $out['lookup'] = [Locale::lookup(['de', 'en_US'], 'en_GB', false, 'x'), Locale::lookup(['de', 'en_US'], 'en_US', false, 'x'), Locale::lookup(['de'], 'fr', false, 'dflt')];
        $out['consts'] = [Locale::ACTUAL_LOCALE, Locale::VALID_LOCALE, Locale::LANG_TAG, Locale::REGION_TAG];
        foreach (['fr-CA', 'EN_us', 'en_ZZ', 'en_US_foo', 'en_USA', 'fil', 'de_DE@collation=phonebook', 'pt_PT', 'zh_Hans_CN', 'es_MX', 'de_AT', 'nl_BE'] as $l) {
            $f = new NumberFormatter($l, NumberFormatter::DECIMAL);
            $out['fmt:' . $l] = [$f->getLocale(), $f->getLocale(Locale::VALID_LOCALE), $f->format(1234567.891)];
        }
        foreach (['zz', 'qq', 'abc', 'xx_US', 'e', 'C', '_US', '1'] as $l) {
            try {
                new NumberFormatter($l, 1);
                $out['bad:' . $l] = 'ok';
            } catch (\Throwable $e) {
                $out['bad:' . $l] = [get_class($e), $e->getMessage()];
            }
        }
        $created = NumberFormatter::create('de_DE', NumberFormatter::DECIMAL);
        $sub = SubFormatter::create('en', NumberFormatter::DECIMAL);
        $out['create'] = [get_class($created), $created->format(1234.5), get_class($sub), $sub instanceof NumberFormatter, (new SubFormatter('en', 1))->format(1.5)];
        try {
            NumberFormatter::create('xx', 1);
        } catch (\Throwable $e) {
            $out['create'][] = [get_class($e), $e->getMessage()];
        }
        try {
            numfmt_create('xx', 1);
        } catch (\Throwable $e) {
            $out['create'][] = [get_class($e), $e->getMessage()];
        }
        try {
            new NumberFormatter('en_US', 0, '#.##.#');
        } catch (\Throwable $e) {
            $out['create'][] = [get_class($e), $e->getMessage()];
        }
        $n = numfmt_create('de_DE', NumberFormatter::DECIMAL);
        $out['procedural'] = [
            numfmt_format($n, 1234.5),
            numfmt_format($n, 1234.5, NumberFormatter::TYPE_INT32),
            numfmt_set_attribute($n, NumberFormatter::FRACTION_DIGITS, 3),
            numfmt_get_attribute($n, NumberFormatter::MAX_FRACTION_DIGITS),
            numfmt_format($n, 1234.5),
            numfmt_get_pattern($n),
            numfmt_set_pattern($n, '#,##0.0'),
            numfmt_format($n, 1234.55),
            numfmt_get_locale($n),
            numfmt_get_symbol($n, NumberFormatter::DECIMAL_SEPARATOR_SYMBOL),
            numfmt_set_symbol($n, NumberFormatter::DECIMAL_SEPARATOR_SYMBOL, ';'),
            numfmt_format($n, 1234.55),
            numfmt_set_text_attribute($n, NumberFormatter::POSITIVE_PREFIX, '+'),
            numfmt_get_text_attribute($n, NumberFormatter::POSITIVE_PREFIX),
            numfmt_format($n, 5),
            numfmt_parse($n, '+1.234;5'),
            numfmt_get_error_code($n),
            numfmt_get_error_message($n),
            numfmt_parse($n, 'zzz'),
            numfmt_get_error_code($n),
            numfmt_get_error_message($n),
            intl_get_error_code(),
            intl_get_error_message(),
            intl_is_failure(0),
            intl_is_failure(1),
            intl_error_name(9),
        ];
        $c = numfmt_create('en_US', NumberFormatter::CURRENCY);
        $out['procedural_currency'] = [numfmt_format_currency($c, 12.5, 'EUR'), numfmt_format_currency($c, -3, 'USD')];
        try {
            numfmt_format('x', 1);
        } catch (\Throwable $e) {
            $out['procedural_currency'][] = [get_class($e), $e->getMessage()];
        }
        Locale::setDefault('de_DE');
        $out['setdefault'] = [Locale::getDefault(), locale_get_default(), (new NumberFormatter('', NumberFormatter::DECIMAL))->format(1234.5), (new NumberFormatter(Locale::getDefault(), NumberFormatter::CURRENCY))->formatCurrency(5, 'EUR')];
        locale_set_default('en_US');
        $out['setdefault'][] = (new NumberFormatter('', NumberFormatter::DECIMAL))->format(1234.5);
        $out['reflect'] = [\extension_loaded('intl'), \class_exists('NumberFormatter'), \class_exists('Locale'), \function_exists('numfmt_create'), (new \ReflectionClass('NumberFormatter'))->getConstant('TYPE_DOUBLE'), \defined('NumberFormatter::DECIMAL'), \constant('NumberFormatter::CURRENCY_ACCOUNTING')];
        return $out;
    }
}
