<?php

namespace Cases;

use NumberFormatter;

class LaravelNumber
{
    protected static $locale = 'en';

    protected static $currency = 'USD';

    public static function format(int|float $number, ?int $precision = null, ?int $maxPrecision = null, ?string $locale = null)
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::DECIMAL);

        if (! is_null($maxPrecision)) {
            $formatter->setAttribute(NumberFormatter::MAX_FRACTION_DIGITS, $maxPrecision);
        } elseif (! is_null($precision)) {
            $formatter->setAttribute(NumberFormatter::FRACTION_DIGITS, $precision);
        }

        return $formatter->format(static::withoutNegativeZero($number, $formatter->format(...)));
    }

    public static function parse(string $string, ?int $type = NumberFormatter::TYPE_DOUBLE, ?string $locale = null): int|float|false
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::DECIMAL);

        return $formatter->parse($string, $type);
    }

    public static function spell(int|float $number, ?string $locale = null, ?int $after = null, ?int $until = null)
    {
        if (! is_null($after) && $number <= $after) {
            return static::format($number, locale: $locale);
        }

        if (! is_null($until) && $number >= $until) {
            return static::format($number, locale: $locale);
        }

        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::SPELLOUT);

        return $formatter->format($number);
    }

    public static function ordinal(int|float $number, ?string $locale = null)
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::ORDINAL);

        return $formatter->format($number);
    }

    public static function spellOrdinal(int|float $number, ?string $locale = null)
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::SPELLOUT);

        $formatter->setTextAttribute(NumberFormatter::DEFAULT_RULESET, '%spellout-ordinal');

        return $formatter->format($number);
    }

    public static function percentage(int|float $number, int $precision = 0, ?int $maxPrecision = null, ?string $locale = null)
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::PERCENT);

        if (! is_null($maxPrecision)) {
            $formatter->setAttribute(NumberFormatter::MAX_FRACTION_DIGITS, $maxPrecision);
        } else {
            $formatter->setAttribute(NumberFormatter::FRACTION_DIGITS, $precision);
        }

        return $formatter->format(static::withoutNegativeZero($number / 100, $formatter->format(...)));
    }

    public static function currency(int|float $number, string $in = '', ?string $locale = null, ?int $precision = null)
    {
        $formatter = new NumberFormatter($locale ?? static::$locale, NumberFormatter::CURRENCY);

        if (! is_null($precision)) {
            $formatter->setAttribute(NumberFormatter::FRACTION_DIGITS, $precision);
        }

        $currency = ! empty($in) ? $in : static::$currency;

        return $formatter->formatCurrency(
            static::withoutNegativeZero($number, fn ($number) => $formatter->formatCurrency($number, $currency)),
            $currency,
        );
    }

    protected static function withoutNegativeZero(int|float $number, callable $format)
    {
        if ($number == 0) {
            return 0;
        }

        return $number < 0 && $format(abs($number)) === $format(0) ? 0 : $number;
    }
}

class NumberFormatterLaravel
{
    public function run()
    {
        return [
            'format' => [
                LaravelNumber::format(1234.5, precision: 2),
                LaravelNumber::format(1234.5),
                LaravelNumber::format(0),
                LaravelNumber::format(-0.0001, precision: 2),
                LaravelNumber::format(1234567.891, maxPrecision: 1),
                LaravelNumber::format(1234567.891, precision: 0),
                LaravelNumber::format(25, locale: 'de'),
                LaravelNumber::format(1234.567, precision: 2, locale: 'fr'),
                LaravelNumber::format(1234.567, precision: 2, locale: 'nl'),
                LaravelNumber::format(-1234.567, maxPrecision: 2, locale: 'ja'),
                LaravelNumber::format(100000000, locale: 'en_IN'),
            ],
            'currency' => [
                LaravelNumber::currency(10, 'USD'),
                LaravelNumber::currency(10),
                LaravelNumber::currency(1234.567, 'EUR'),
                LaravelNumber::currency(1234.567, 'EUR', 'de'),
                LaravelNumber::currency(1234.567, 'GBP', 'en_GB', 2),
                LaravelNumber::currency(500, 'JPY', 'ja'),
                LaravelNumber::currency(-0.001, 'USD'),
                LaravelNumber::currency(0, 'USD'),
                LaravelNumber::currency(99.999, 'USD', precision: 0),
                LaravelNumber::currency(12.5, 'BRL', 'pt_BR'),
                LaravelNumber::currency(12.5, 'EUR', 'es'),
                LaravelNumber::currency(12.5, 'EUR', 'it'),
            ],
            'percentage' => [
                LaravelNumber::percentage(10),
                LaravelNumber::percentage(10, precision: 2),
                LaravelNumber::percentage(0.5, maxPrecision: 3),
                LaravelNumber::percentage(-0.001),
                LaravelNumber::percentage(100, locale: 'de'),
                LaravelNumber::percentage(33.333, precision: 1, locale: 'fr'),
            ],
            'parse' => [
                LaravelNumber::parse('1,234.5'),
                LaravelNumber::parse('1,234.5', NumberFormatter::TYPE_INT64),
                LaravelNumber::parse('1.234,5', locale: 'de'),
                LaravelNumber::parse('nope'),
            ],
            'spell' => [
                LaravelNumber::spell(102),
                LaravelNumber::spell(5.5),
                LaravelNumber::spell(10, after: 50),
                LaravelNumber::spell(100, until: 50),
                LaravelNumber::ordinal(1),
                LaravelNumber::ordinal(22),
                LaravelNumber::ordinal(113),
                LaravelNumber::spellOrdinal(3),
                LaravelNumber::spellOrdinal(21),
                LaravelNumber::spellOrdinal(100),
            ],
        ];
    }
}
