<?php

namespace Cases;

#[\Attribute(\Attribute::TARGET_ALL)]
abstract class RfHookAttribute
{
}

#[\Attribute(\Attribute::TARGET_PROPERTY)]
class RfLocked extends RfHookAttribute
{
    public function __construct(public bool $strict = true)
    {
    }
}

#[\Attribute(\Attribute::TARGET_PROPERTY | \Attribute::TARGET_METHOD)]
class RfValidate extends RfHookAttribute
{
    public function __construct(public string $rule, public array $messages = [])
    {
    }
}

trait RfWithPagination
{
    public int $page = 1;

    #[RfLocked]
    public ?string $cursor;
}

abstract class RfComponent
{
    public $id = 'base';

    protected array $listeners = ['refresh' => 'onRefresh'];

    private string $secret = 'base-secret';

    public static int $instances = 0;

    public function getId()
    {
        return $this->id;
    }
}

#[\AllowDynamicProperties]
class RfCounter extends RfComponent
{
    use RfWithPagination;

    #[RfLocked(strict: false)]
    public int $count = 0;

    #[RfValidate('required|min:3', messages: ['required' => 'needed'])]
    public string $title;

    public array $items;

    public ?RfCounter $parent = null;

    public readonly string $token;

    protected static $registry = ['a' => 1];

    private float $ratio = 1.5;

    public function __construct(public string $label = 'counter', protected readonly int|string $key = 7)
    {
    }

    public function boot(): void
    {
        $this->token = 'tok';
    }
}

class RfPropertyCase
{
    public function run()
    {
        $object = new RfCounter();
        $rc = new \ReflectionClass($object);
        $names = fn ($list) => array_map(fn ($p) => $p->getName() . '@' . $p->getDeclaringClass()->getShortName(), $list);
        $public = $names($rc->getProperties(\ReflectionProperty::IS_PUBLIC));
        $nonStatic = array_values(array_filter($rc->getProperties(), fn ($p) => $p->isPublic() && !$p->isStatic() && $p->isDefault()));
        $values = [];
        foreach ($nonStatic as $property) {
            if (!$property->isInitialized($object)) {
                $type = $property->getType();
                $values[$property->getName()] = $type && $type->getName() === 'array' ? [] : null;
            } else {
                $values[$property->getName()] = $property->getValue($object);
            }
        }
        $details = [];
        foreach ($rc->getProperties() as $property) {
            $type = $property->getType();
            $details[$property->getName()] = [
                $property->getModifiers(),
                $property->isPublic(),
                $property->isProtected(),
                $property->isPrivate(),
                $property->isStatic(),
                $property->isReadOnly(),
                $property->isPromoted(),
                $property->hasType(),
                $type === null ? null : [(string) $type, $type->allowsNull(), get_class($type)],
                $property->hasDefaultValue(),
                $property->getDefaultValue(),
                $property->class,
            ];
        }
        $attributes = [];
        foreach ($rc->getProperties() as $property) {
            foreach ($property->getAttributes(RfHookAttribute::class, \ReflectionAttribute::IS_INSTANCEOF) as $attribute) {
                $instance = $attribute->newInstance();
                $attributes[] = [$property->getName(), $attribute->getName(), $attribute->getArguments(), $attribute->getTarget(), get_object_vars($instance)];
            }
        }
        $exact = count($rc->getProperty('count')->getAttributes(RfHookAttribute::class));
        $title = new \ReflectionProperty(RfCounter::class, 'title');
        $title->setValue($object, 'Hello');
        $uninitialized = [];
        try {
            $title2 = new \ReflectionProperty($object, 'items');
            $title2->getValue($object);
        } catch (\Error $e) {
            $uninitialized[] = $e->getMessage();
        }
        try {
            $object->items;
        } catch (\Error $e) {
            $uninitialized[] = $e->getMessage();
        }
        $object->boot();
        $object->items[] = 'first';
        $missing = null;
        try {
            new \ReflectionProperty(RfCounter::class, 'secret');
        } catch (\ReflectionException $e) {
            $missing = $e->getMessage();
        }
        $statics = new \ReflectionProperty(RfCounter::class, 'registry');
        $statics->setValue(null, ['b' => 2]);
        $object->dynamicProp = 'dyn';
        $ro = new \ReflectionObject($object);
        $dynamic = array_map(fn ($p) => [$p->getName(), $p->isDefault()], array_slice($ro->getProperties(), -1));
        return [
            $public,
            $names($rc->getProperties(\ReflectionProperty::IS_PROTECTED | \ReflectionProperty::IS_PRIVATE)),
            $names($rc->getProperties(\ReflectionProperty::IS_STATIC)),
            $names($rc->getProperties(\ReflectionProperty::IS_READONLY)),
            $values,
            $details,
            $attributes,
            $exact,
            $object->title,
            $uninitialized,
            $title->isInitialized($object),
            (new \ReflectionProperty($object, 'token'))->isInitialized($object),
            (new \ReflectionProperty($object, 'token'))->getValue($object),
            $object->items,
            (function ($keys) { sort($keys); return $keys; })(array_keys(get_object_vars(new RfCounter()))),
            $missing,
            $rc->hasProperty('secret'),
            $rc->hasProperty('listeners'),
            (new \ReflectionClass(RfComponent::class))->hasProperty('secret'),
            $statics->getValue(),
            $rc->getStaticPropertyValue('instances'),
            $rc->getDefaultProperties(),
            $dynamic,
            $ro->hasProperty('dynamicProp'),
            isset($object->cursor),
            $object->cursor ?? 'unset',
            $rc->getTraitNames(),
            array_keys($rc->getTraits()),
            (new \ReflectionClass(RfComponent::class))->getTraitNames(),
        ];
    }
}
