<?php

namespace Cases;

#[\Attribute(\Attribute::TARGET_CLASS_CONSTANT)]
class RfLabel
{
    public function __construct(public string $text)
    {
    }
}

interface RfHasDefaults
{
    const LIMIT = 10;
}

enum RfPlan: string implements RfHasDefaults
{
    #[RfLabel('Free tier')]
    case Free = 'free';
    case Pro = 'pro';

    const DEFAULT = self::Free;

    public function label(): string
    {
        return ucfirst($this->value);
    }
}

enum RfSuit
{
    case Hearts;
    case Spades;
}

enum RfLevel: int
{
    case Low = 1;
    case High = 10;
}

class RfConstBase
{
    public const A = 'a';
    protected const B = 'b';
    private const C = 'c';
    #[RfLabel('dee')]
    final public const D = 'd';
}

class RfConstChild extends RfConstBase implements RfHasDefaults
{
    public const E = 'e';
    public const A = 'a2';
}

class RfEnumCase
{
    public function run()
    {
        $enum = new \ReflectionEnum(RfPlan::class);
        $cases = array_map(fn ($c) => [get_class($c), $c->getName(), $c->getValue(), $c->getBackingValue(), $c->isEnumCase(), $c->getEnum()->getName()], $enum->getCases());
        $unit = new \ReflectionEnum(RfSuit::class);
        $notEnum = null;
        try {
            new \ReflectionEnum(RfConstBase::class);
        } catch (\ReflectionException $e) {
            $notEnum = $e->getMessage();
        }
        $child = new \ReflectionClass(RfConstChild::class);
        $constants = [];
        foreach ($child->getReflectionConstants() as $constant) {
            $constants[] = [
                $constant->getName(),
                $constant->getValue(),
                $constant->getDeclaringClass()->getShortName(),
                $constant->getModifiers(),
                $constant->isPublic(),
                $constant->isFinal(),
                $constant->isEnumCase(),
                array_map(fn ($a) => $a->newInstance()->text, $constant->getAttributes()),
            ];
        }
        $base = new \ReflectionClass(RfConstBase::class);
        $label = (new \ReflectionClassConstant(RfPlan::class, 'Free'))->getAttributes(RfLabel::class)[0]->newInstance()->text;
        return [
            $enum->isEnum(),
            $enum->isBacked(),
            (string) $enum->getBackingType(),
            $cases,
            $enum->hasCase('Pro'),
            $enum->hasCase('DEFAULT'),
            $enum->getCase('Pro')->getValue(),
            $unit->isBacked(),
            $unit->getBackingType(),
            array_map(fn ($c) => [get_class($c), $c->getValue()], $unit->getCases()),
            (new \ReflectionEnum(RfLevel::class))->getCase('High')->getBackingValue(),
            $notEnum,
            $constants,
            $child->getConstants(),
            $base->getConstants(),
            $base->getConstants(\ReflectionClassConstant::IS_PRIVATE),
            $child->hasConstant('C'),
            $child->getConstant('LIMIT'),
            $child->getConstant('NOPE'),
            array_keys($enum->getConstants()),
            $label,
            (new \ReflectionClass(RfPlan::class))->isInstantiable(),
            (new \ReflectionClass(RfPlan::class))->isFinal(),
            (new \ReflectionClass(RfPlan::class))->implementsInterface(\BackedEnum::class),
            (new \ReflectionClassConstant(RfPlan::class, 'DEFAULT'))->isEnumCase(),
            $enum->getMethod('label')->invoke(RfPlan::Pro),
        ];
    }
}
